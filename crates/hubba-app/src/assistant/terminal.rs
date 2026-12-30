//! `hubba chat`: the assistant in a terminal. For trying it without the window, and for the
//! test that asks it everyday questions.

use std::io::{self, BufRead as _, Write as _};
use std::path::Path;
use std::time::Duration;

use super::{Assistant, Command, Event};

pub fn run(data_dir: &Path) {
    let assistant = Assistant::open(data_dir, || {});
    talk(&assistant);
    if !assistant.close(Duration::from_secs(20)) {
        eprintln!("hubba: the model may still be on the graphics card for a few minutes");
    }
}

fn talk(assistant: &Assistant) {
    let mut last = None;
    // The answer so far doesn't end its line.
    let mut in_line = false;
    while let Ok(event) = assistant.events.recv() {
        let text = matches!(event, Event::Text(_));
        if in_line && !text {
            println!();
        }
        in_line = text;
        match event {
            Event::Waking => println!("Waking up…"),
            Event::Busy { free, needed } => {
                let question = format!(
                    "Your graphics card is busy ({free} MB free, {needed} MB needed). Start anyway?"
                );
                if !yes(&question) {
                    return;
                }
                assistant.send(Command::StartAnyway);
            }
            Event::Text(text) => {
                print!("{text}");
                let _ = io::stdout().flush();
            }
            Event::Choices(choices) => {
                let all: Vec<String> = choices.iter().map(|c| format!("[{}]", c.label)).collect();
                println!("  {}", all.join(" "));
            }
            Event::Changed(number, change) => {
                let how = if change.can_undo { " (/undo)" } else { "" };
                let task = change.task.map_or_default(|t| format!(" [{t}]"));
                println!("* {}{task}{how}", change.text);
                last = Some(number);
            }
            Event::Undone(_) => println!("* Taken back"),
            Event::Ask(q) => {
                let about = q.about.replace('\n', "; ");
                let question = format!("{} {about}  y = {}, n = {}", q.title, q.yes, q.no);
                assistant.send(Command::Answer(yes(&question)));
            }
            // Changed in the window, and only in chats on other devices.
            Event::Manner { .. } | Event::Use { .. } => {}
            Event::Failed(why) => println!("! {why}"),
            Event::Ready => {
                let Some(text) = read("> ") else {
                    return;
                };
                assistant.send(match (text.trim(), last) {
                    ("/undo", Some(number)) => Command::Undo(number),
                    (text, _) => Command::Say(text.to_owned()),
                });
            }
        }
    }
}

fn yes(question: &str) -> bool {
    read(&format!("? {question} ")).is_some_and(|a| a.trim().eq_ignore_ascii_case("y"))
}

/// The next line the person writes. `None`: there are no more.
fn read(prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(n) if n > 0 => Some(line),
        _ => None,
    }
}
