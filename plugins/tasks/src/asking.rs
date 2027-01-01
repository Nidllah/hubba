//! An AI asks the person something, and the person has answered (T-241).
//!
//! A question is a note that starts with "Waiting for you:" (see [`Task::waiting`]). An AI
//! writes one with the tool `ask_person`, which wants a real question; a plain note that
//! begins that way counts just the same. Any newer note ends it, so "Answered" is a note
//! too: it syncs to devices with an older hubba, and every AI reads it in the log.

use hubba_core::plugin::args;
use hubba_core::time::now_unix;
use serde_json::{json, Value};

use crate::model::{first_sentence, question, Board, Note, Status, Task};
use crate::short_notes::LONG_NOTE;

/// What the "Answered" button writes in the person's log.
pub const ANSWERED: &str = "Answered";

/// What an AI is told after it asked.
const WAIT: &str = "The card now shows your question. Ask the person in the chat too, if you have \
one. Then wait for the answer to this: don't guess it. Work on something that doesn't depend on \
it meanwhile, or stop here. When the answer comes in the chat, write it in a note (add_note) at \
once: that takes the question off the card.";

/// What an AI is told when the person pressed "Answered".
const LOOK: &str = "The person says that your question is answered, not what the answer is. Look \
in the task, its notes and your chat. Found nothing? Ask again (ask_person), don't guess.";

const NO_QUESTION: &str = "`question` must be one clear question that the person can answer from \
the card alone, ending with \"?\", e.g. \"Should old accounts be moved too?\" or \"Can you \
restart the PC and tell me if hubba opens?\"";

impl Board {
    /// The person has answered what an AI asks on this task. Returns the note that says so,
    /// for [`Board::take_back_note`]. `None`: nothing is asked there.
    pub fn answered(&mut self, id: u64) -> Option<Note> {
        self.get(id)?.waiting()?;
        self.add_my_note(id, ANSWERED, now_unix())
    }

    /// "Undo" of [`Board::answered`]: the question is open again.
    pub fn not_answered(&mut self, id: u64) -> bool {
        let last = self.get(id).and_then(|t| t.notes.last());
        let Some(note) = last.filter(|n| says_answered(n)).cloned() else {
            return false;
        };
        self.take_back_note(id, &note)
    }
}

/// What a finished task's card tells when an AI had asked the person something (T-252).
#[derive(Debug, PartialEq)]
pub struct Choice<'a> {
    pub answer: String,
    /// Who went on with it, and the newest thing they said.
    pub result: Option<(&'a str, String)>,
}

impl Task {
    /// The person's own answer to the last question on a task in Done, and what came of it.
    /// Read from the order of the notes, so no AI can point at the wrong one. `None` too when
    /// only an AI wrote the answer down, or "Already answered" was pressed: what the person
    /// said isn't known then.
    pub fn choice(&self) -> Option<Choice<'_>> {
        if self.status != Status::Done {
            return None;
        }
        // (A note that was made shorter still asks if it did, see `shorten_note`.)
        let asks = |n: &Note| n.author != "me" && question(&n.text).is_some();
        let asked = self.notes.iter().rposition(asks)?;
        let after = &self.notes[asked + 1..];
        // All the person wrote before an AI went on: "B." may be followed by "No, A!".
        let said = after.iter().take_while(|n| n.author == "me");
        let said = said.filter(|n| !says_answered(n));
        let said: Vec<String> = said.map(|n| first_sentence(&n.text)).collect();
        let answer = said.join(" ");
        if answer.trim().is_empty() {
            return None;
        }
        let result = after.iter().rfind(|n| n.author != "me").map(|n| {
            let who = match n.author.trim() {
                "" | "agent" => "AI",
                name => name,
            };
            (who, first_sentence(self.note_text(n)))
        });
        Some(Choice { answer, result })
    }
}

fn says_answered(n: &Note) -> bool {
    n.author == "me" && n.text == ANSWERED
}

/// For an AI, while the newest note is the button's: what was asked, when the person pressed
/// it, and where the answer is.
pub fn answered_json(t: &Task) -> Option<Value> {
    let [.., asked, last] = t.notes.as_slice() else {
        return None;
    };
    let question = question(t.note_text(asked)).filter(|_| says_answered(last))?;
    Some(json!({"question": question, "at": last.at, "next": LOOK}))
}

/// What an AI wants to ask, checked: a small model gladly asks "input needed".
fn checked(a: &Value) -> Result<String, String> {
    let text = args::str(a, "question").unwrap_or_default().trim();
    let text = question(text).unwrap_or(text);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let long = text.chars().count();
    // (Chinese and Japanese have no spaces, and other marks.)
    let one_word = text.is_ascii() && !text.contains(' ');
    if one_word || !text.contains(['?', '\u{ff1f}', '\u{61f}']) {
        return Err(NO_QUESTION.into());
    }
    if long > LONG_NOTE {
        return Err(format!(
            "`question` is {long} characters, at most {LONG_NOTE}: ask one short question, and put the background in save_ai_note or the chat"
        ));
    }
    Ok(text)
}

/// The tool `ask_person`, on task `t`.
pub fn ask(t: &mut Task, a: &Value) -> Result<&'static str, String> {
    let asked = checked(a)?;
    if t.status == Status::Done || t.is_archived() {
        return Err(format!(
            "{} is finished, and a card there shows no question: set its status to \"in_progress\" first (update_task), or ask on the task it is about",
            t.key()
        ));
    }
    // Asked again word for word: it is on the card already.
    if t.waiting().is_none_or(|w| w.question != asked) {
        let at = t.next_note_at(now_unix());
        t.notes.push(Note {
            at,
            author: args::str(a, "author").unwrap_or("agent").to_owned(),
            text: format!("Waiting for you: {asked}"),
            from_device: None,
        });
        t.touch();
    }
    Ok(WAIT)
}

/// An AI went on with a task whose question `asked` was open: remind it. Not a stop, the
/// person may have answered in the chat.
pub fn still_open(t: &Task, asked: &str) -> Option<String> {
    let key = t.key();
    match t.waiting() {
        Some(w) if w.question == asked => Some(format!(
            "Your question on {key} is still open: “{asked}”. Did the person answer in the chat? Then write the answer in a note (add_note) now. If not, don't guess it: leave that part and do something else."
        )),
        // It asks something else now, or the task is finished (see `Forgot::Answer`).
        Some(_) => None,
        None if t.status == Status::Done || t.is_archived() => None,
        None => Some(format!(
            "Your note took the question “{asked}” off the card of {key}. That is right if the person has answered it. If they haven't, ask it again with ask_person."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task in Done with these notes, and what its card tells: the answer and the result.
    fn told(notes: &[(&str, &str)]) -> Option<(String, Option<String>)> {
        let mut b = Board::default();
        let t = b.create("x");
        for (at, (author, text)) in (1..).zip(notes) {
            t.notes.push(Note {
                at,
                author: (*author).into(),
                text: (*text).into(),
                from_device: None,
            });
        }
        assert_eq!(t.choice(), None, "not done yet");
        t.set_status(Status::Done);
        let c = t.choice()?;
        Some((
            c.answer,
            c.result.map(|(who, text)| format!("{who}: {text}")),
        ))
    }

    #[test]
    fn a_finished_card_tells_what_was_chosen() {
        let ask = ("Codex", "Waiting for you: A or B?");
        let (answer, done) = (
            ("me", "B. Keep the words. Thanks!"),
            ("Codex", "Icons and words now. Tested too."),
        );
        let b = || "B. Keep the words.".to_owned();
        let made = || Some("Codex: Icons and words now.".to_owned());
        assert_eq!(told(&[ask, answer, done]), Some((b(), made())));
        // What the person says later is no answer, and what they correct at once is.
        let thanks = ("me", "Looks good");
        assert_eq!(told(&[ask, answer, done, thanks]), Some((b(), made())));
        assert_eq!(
            told(&[ask, ("me", "B"), ("me", "No, A!"), done]),
            Some(("B No, A!".into(), made()))
        );
        assert_eq!(told(&[ask, answer]), Some((b(), None)));
        assert_eq!(
            told(&[ask, ("me", ANSWERED), answer, ("agent", "Done")]),
            Some((b(), Some("AI: Done".into())))
        );
        // Only the last question, and only the person's own words.
        for notes in [
            &[answer, done] as &[_],
            &[ask],
            &[ask, answer, done, ask],
            &[ask, answer, ask, ("me", ANSWERED), done],
            &[ask, done, thanks],
            &[("me", "Waiting for you: my own"), answer, done],
        ] {
            assert_eq!(told(notes), None, "{notes:?}");
        }
    }
}
