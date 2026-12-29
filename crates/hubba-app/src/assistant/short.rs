//! Answers that can be read at a glance.
//!
//! The model writes long now and then, and the more rules it gets about how to write, the
//! more often it forgets to do what was asked (T-32). So it writes as it likes, and hubba
//! makes it shorter afterwards: lists of tasks by itself, other text with the model's help.

use hubba_core::chat::parts;

/// What the model is told when it makes an answer shorter.
pub const STYLE: &str = include_str!("STYLE.md");

/// Tasks in a list. The board shows the rest.
const TASKS: usize = 10;

/// Can it be shown as it is? About two sentences, or a short list. `many`: all its
/// questions are wanted, not only one.
pub fn is_short(answer: &str, many: bool) -> bool {
    let lines = answer.lines().filter(|l| !l.trim().is_empty()).count();
    answer.chars().count() <= 220 && lines <= 6 && (many || answer.matches('?').count() <= 1)
}

/// A list of tasks with only their keys and titles, and the question about it if there is
/// one. `None`: the answer isn't such a list. `tasks`: every key and title.
pub fn task_list(answer: &str, tasks: &[(String, String)]) -> Option<String> {
    let mut list = Vec::new();
    let mut question = None;
    for line in answer.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let mut named = keys(line);
        if line.ends_with('?') && keys(line).next().is_none() && !line.starts_with(['-', '*']) {
            question = Some(line);
        }
        let task = match (named.next(), named.next()) {
            (Some(key), None) => tasks.iter().find(|t| t.0 == key),
            // It leaves the keys out now and then.
            (None, _) if line.starts_with(['-', '*']) => {
                let mut found = tasks.iter().filter(|t| line.contains(t.1.as_str()));
                found.next().filter(|_| found.next().is_none())
            }
            _ => None,
        };
        let Some((key, title)) = task else {
            continue;
        };
        // Something else about the task? Then it isn't ours to leave out.
        if !line.contains(title.as_str()) {
            return None;
        }
        list.push(format!("- {key} {title}"));
    }
    if list.len() < 3 {
        return None;
    }
    // Two more fit better than a line that says so.
    if list.len() > TASKS + 2 {
        let more = list.len() - TASKS;
        list.truncate(TASKS);
        list.push(format!("- … +{more}"));
    }
    // Last, wherever it stood.
    list.extend(question.map(str::to_owned));
    Some(list.join("\n"))
}

/// Is `short` only about tasks that `long` is about? A small model makes one up now and then.
pub fn is_faithful(short: &str, long: &str) -> bool {
    !short.trim().is_empty() && keys(short).all(|key| keys(long).any(|k| k == key))
}

fn keys(text: &str) -> impl Iterator<Item = &str> {
    parts(text).into_iter().filter(|p| p.1).map(|p| p.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tasks(n: usize) -> Vec<(String, String)> {
        let task = |i| (format!("HOME-{i}"), format!("Task {i}!"));
        (1..=n).map(task).collect()
    }

    #[test]
    fn a_list_of_tasks_is_keys_and_titles() {
        let answer = "Here is all:\n\n**home:**\n- HOME-1 | Task 1! | todo | high\n\
            - Task 2! (done)\n3. HOME-3 Task 3!\n\nWhere do you want to start?";
        assert_eq!(
            task_list(answer, &tasks(3)).unwrap(),
            "- HOME-1 Task 1!\n- HOME-2 Task 2!\n- HOME-3 Task 3!\nWhere do you want to start?"
        );
    }

    #[test]
    fn a_question_before_the_list_is_kept() {
        let answer = "Which one?\n- HOME-1 Task 1!\n- HOME-2 Task 2!\n- HOME-3 Task 3!";
        let list = task_list(answer, &tasks(3)).unwrap();
        assert!(list.ends_with("Task 3!\nWhich one?"), "{list}");
    }

    #[test]
    fn a_long_list_says_how_many_more() {
        let all: Vec<String> = (tasks(13).iter())
            .map(|(k, t)| format!("- {k} {t} (todo)"))
            .collect();
        let short = task_list(&all.join("\n"), &tasks(13)).unwrap();
        assert_eq!(short.lines().count(), 11);
        assert!(short.ends_with("- HOME-10 Task 10!\n- … +3"), "{short}");
    }

    #[test]
    fn what_is_said_about_a_task_stays() {
        let says = "- HOME-1 waits for you\n- HOME-2 Task 2!\n- HOME-3 Task 3!";
        assert_eq!(task_list(says, &tasks(3)), None);
        assert_eq!(task_list("HOME-1 Task 1! is done.", &tasks(3)), None);
    }

    #[test]
    fn made_up_tasks_are_found() {
        assert!(is_faithful(
            "HOME-1 is done.",
            "I have finished HOME-1 now."
        ));
        assert!(!is_faithful(
            "- HOME-2 Paint",
            "I have finished HOME-1 now."
        ));
        assert!(!is_faithful(" ", "Anything"));
    }
}
