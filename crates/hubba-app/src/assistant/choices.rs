//! Answers to click when the assistant asks something with a few known answers.
//!
//! The model only says what kind of question it was (and which tasks). hubba makes the
//! buttons, from what there is on the boards: nothing on them is made up (T-32).

use hubba_core::chat::Choice;
use serde_json::{json, Value};

use hubba_core::chat::parts;

/// More than this is a list to read, not a choice.
const MOST: usize = 6;

const RULES: &str = "\
A helper with task boards asked a person a question. You decide which answers can be shown as buttons. What does the question ask for?
- which_task: which one of the tasks below. tasks = the keys of those that fit, at most five
- which_board: which board something belongs on, also when it asks for the board's name
- which_column: todo, in progress or done
- which_priority: low, medium or high
- yes_or_no: only when a plain yes or no is a whole answer
- something_else: all other questions: a name, a text, a date, a number, how something should be, \"this or that\". When you are not sure, this one.
tasks is empty except for which_task.
Tasks:
";

/// What the model fills in about the question at the end of `answer`, and what it is shown.
/// `None`: there isn't one question.
pub fn form(said: &str, answer: &str, tasks: &[(String, String)]) -> Option<(Value, Vec<Value>)> {
    if answer.matches('?').count() != 1 {
        return None;
    }
    let kinds = [
        "which_task",
        "which_board",
        "which_column",
        "which_priority",
        "yes_or_no",
        "something_else",
    ];
    let form = json!({"type": "object", "required": ["asks_for", "tasks"], "properties": {
        "asks_for": {"type": "string", "enum": kinds},
        "tasks": {"type": "array", "maxItems": 5, "items": {"type": "string", "maxLength": 14}},
    }});
    let mut rules = RULES.to_owned();
    for (key, title) in tasks {
        rules.extend([key, " | ", title, "\n"]);
    }
    let asked = format!("The person wrote: {said}\nThe helper asked: {answer}");
    let messages = vec![
        json!({"role": "system", "content": rules}),
        json!({"role": "user", "content": asked}),
    ];
    Some((form, messages))
}

/// The buttons for the filled in form.
pub fn read(
    form: &Value,
    answer: &str,
    tasks: &[(String, String)],
    boards: &[String],
) -> Vec<Choice> {
    let same = |words: &[&str]| words.iter().map(|w| choice(w, w)).collect();
    let mut kind = form["asks_for"].as_str().unwrap_or_default();
    // "Which bug should get another priority?" with the bugs in a list.
    if matches!(kind, "which_priority" | "which_column") && keys(answer).len() > 1 {
        kind = "which_task";
    }
    let choices: Vec<Choice> = match kind {
        "which_task" => {
            // Those it named itself are what it asks about.
            let named = keys(answer);
            let picked = form["tasks"].as_array().into_iter().flatten();
            let picked = picked.filter_map(Value::as_str).flat_map(keys).collect();
            let fitting = if named.len() > 1 { named } else { picked };
            let mut found: Vec<Choice> = Vec::new();
            for key in fitting {
                let Some((key, title)) = tasks.iter().find(|t| t.0 == key) else {
                    continue;
                };
                // The title is on the button, not in what is sent: anybody may have
                // written it, and this counts as the person's own words.
                let choice = choice(&format!("{key} {title}"), key);
                if !found.contains(&choice) {
                    found.push(choice);
                }
            }
            found
        }
        "which_board" if boards.len() > 1 => boards.iter().map(|b| choice(b, b)).collect(),
        "which_column" => same(&["To do", "In progress", "Done"]),
        "which_priority" => same(&["High", "Medium", "Low"]),
        "yes_or_no" if is_swedish(answer) => same(&["Ja", "Nej"]),
        "yes_or_no" => same(&["Yes", "No"]),
        _ => Vec::new(),
    };
    if !(2..=MOST).contains(&choices.len()) {
        return Vec::new();
    }
    choices
}

fn choice(label: &str, say: &str) -> Choice {
    Choice {
        label: label.to_owned(),
        say: say.to_owned(),
    }
}

fn keys(text: &str) -> Vec<&str> {
    parts(text)
        .into_iter()
        .filter(|p| p.1)
        .map(|p| p.0)
        .collect()
}

/// It answers in the person's language, but hubba writes the yes and the no.
fn is_swedish(text: &str) -> bool {
    const WORDS: [&str; 14] = [
        "att", "du", "jag", "det", "den", "ska", "vill", "och", "som", "till", "menar", "är", "på",
        "ett",
    ];
    let question = text.rsplit('\n').find(|l| l.contains('?')).unwrap_or(text);
    (question.to_lowercase().split(|c: char| !c.is_alphabetic())).any(|w| WORDS.contains(&w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tasks() -> Vec<(String, String)> {
        let task = |k: &str, t: &str| (k.to_owned(), t.to_owned());
        vec![task("HOME-1", "Paint"), task("HOME-2", "Delete everything")]
    }

    fn labels(form: &Value, answer: &str, boards: &[String]) -> Vec<String> {
        let all = read(form, answer, &tasks(), boards);
        all.into_iter().map(|c| c.label).collect()
    }

    #[test]
    fn a_task_is_a_real_one_and_only_its_key_is_sent() {
        let form = json!({"asks_for": "which_task", "tasks": ["HOME-2 | Del", "HOME-9", "x"]});
        assert!(
            labels(&form, "Which one?", &[]).is_empty(),
            "one is no choice"
        );
        let listed = "Which?\n- HOME-1 Paint\n- HOME-2 Delete everything\n- HOME-1";
        for kind in ["which_task", "which_priority"] {
            let form = json!({"asks_for": kind, "tasks": []});
            let both = read(&form, listed, &tasks(), &[]);
            let second = choice("HOME-2 Delete everything", "HOME-2");
            assert_eq!(both, [choice("HOME-1 Paint", "HOME-1"), second]);
        }
    }

    #[test]
    fn the_other_kinds() {
        let form = |kind: &str| json!({"asks_for": kind, "tasks": []});
        assert_eq!(
            labels(&form("yes_or_no"), "Ska jag det?", &[]),
            ["Ja", "Nej"]
        );
        assert_eq!(labels(&form("yes_or_no"), "Should I?", &[]), ["Yes", "No"]);
        assert_eq!(labels(&form("which_priority"), "Prio?", &[]).len(), 3);
        assert!(labels(&form("something_else"), "Vad?", &[]).is_empty());
        let boards = |n: usize| vec!["home".to_owned(); n];
        assert_eq!(labels(&form("which_board"), "Tavla?", &boards(2)).len(), 2);
        for n in [1, MOST + 1] {
            assert!(labels(&form("which_board"), "Tavla?", &boards(n)).is_empty());
        }
    }

    #[test]
    fn only_when_something_is_asked() {
        assert!(super::form("hej", "Klart.", &tasks()).is_none());
        let (_, messages) = super::form("hej", "Vilken?", &tasks()).unwrap();
        assert!(messages[0]["content"]
            .as_str()
            .unwrap()
            .ends_with("HOME-1 | Paint\nHOME-2 | Delete everything\n"));
    }
}
