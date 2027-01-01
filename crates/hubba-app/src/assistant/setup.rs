//! What the assistant needs on this computer, and what is missing: for Settings (T-32).

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use hubba_core::theme::{self, Palette};

use super::ollama::{self, Ollama, Trouble};
use super::MODEL;

/// Where the person gets Ollama.
const GET_OLLAMA: &str = "https://ollama.com/download";

/// How often it is looked up again while Settings shows it, so that what the person just
/// installed or started is seen without a button for it.
const AGAIN: Duration = Duration::from_secs(3);

/// How long the answer to "is Ollama on this computer?" is kept otherwise.
const KEPT: Duration = Duration::from_mins(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    NoOllama,
    /// It is installed, but isn't running. Then nobody knows which models it has.
    NotRunning,
    NoModel,
    Ready,
    Other(String),
}

impl State {
    /// Look now. Can take some seconds when nothing answers. Starts nothing.
    pub fn now() -> Self {
        Self::of(ollama::is_installed(), &Ollama::new(ollama::ADDRESS, MODEL))
    }

    fn of(installed: bool, ollama: &Ollama) -> Self {
        if !installed {
            return Self::NoOllama;
        }
        match ollama.has_model() {
            Ok(()) => Self::Ready,
            Err(Trouble::NoOllama) => Self::NotRunning,
            Err(Trouble::NoModel) => Self::NoModel,
            // Also when another Ollama answers: said as in the chat.
            Err(e) => Self::Other(e.to_string()),
        }
    }

    /// For the person, and for an AI that is asked why it doesn't work.
    pub fn text(&self) -> String {
        match self {
            Self::NoOllama => "Ollama is missing on this computer. It is the free program that \
                 runs the assistant."
                .into(),
            Self::NotRunning if ollama::system_starts_it() => format!(
                "Ollama is installed, but it isn't running. Start it to use the assistant: {}",
                ollama::START_SERVICE
            ),
            Self::NotRunning => {
                "Ollama is installed. hubba starts it when you open the chat.".into()
            }
            Self::NoModel => "Ollama is ready, but the assistant's model isn't downloaded yet \
                 (about 7 GB). Run this in a terminal:"
                .into(),
            Self::Ready => "Ready. Press the round button in the corner to chat.".into(),
            Self::Other(why) => why.clone(),
        }
    }

    /// Can the chat be opened here as it is now?
    fn works(&self) -> bool {
        match self {
            Self::Ready => true,
            Self::NotRunning => !ollama::system_starts_it(),
            _ => false,
        }
    }
}

/// What to run in a terminal to download the model.
pub fn download_command() -> String {
    format!("ollama pull {MODEL}")
}

/// Keeps track of it without making the window wait.
#[derive(Default)]
pub struct Setup {
    state: Option<State>,
    /// When it was looked up last.
    at: Option<Instant>,
    coming: Option<Receiver<State>>,
    installed: Option<(Instant, bool)>,
}

impl Setup {
    /// Is Ollama on this computer? Without it nothing runs here, and other devices aren't
    /// told that they could chat with this one.
    pub fn is_installed(&mut self) -> bool {
        match self.installed {
            Some((at, yes)) if at.elapsed() < KEPT => yes,
            _ => {
                let yes = ollama::is_installed();
                self.installed = Some((Instant::now(), yes));
                yes
            }
        }
    }

    fn look(&mut self, ctx: &egui::Context) {
        if let Some(coming) = &self.coming {
            match coming.try_recv() {
                Ok(state) => {
                    self.installed = Some((Instant::now(), state != State::NoOllama));
                    self.state = Some(state);
                    self.at = Some(Instant::now());
                    self.coming = None;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.coming = None;
                    self.at = Some(Instant::now());
                }
            }
        }
        if self.at.is_some_and(|at| at.elapsed() < AGAIN) {
            ctx.request_repaint_after(AGAIN);
            return;
        }
        let (tell, coming) = mpsc::channel();
        let window = ctx.clone();
        let started = std::thread::Builder::new()
            .name("assistant setup".into())
            .spawn(move || {
                let _ = tell.send(State::now());
                window.request_repaint();
            });
        // Not started: `coming` is closed, and it is tried again later.
        drop(started);
        self.coming = Some(coming);
    }

    /// What works or is missing. `host`: the person's other computer whose assistant is used
    /// from here when this one has no Ollama. Returns whether the chat works.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, host: Option<&str>) -> bool {
        self.look(ui.ctx());
        let Some(state) = &self.state else {
            ui.label(RichText::new("Looking for Ollama…").color(p.muted));
            return false;
        };
        if let Some(host) = host.filter(|_| *state == State::NoOllama) {
            let text = format!("✔ Uses the assistant on {host}. Nothing to install here.");
            say(ui, &text, p.success);
            return true;
        }
        if state.works() {
            say(ui, &format!("✔ {}", state.text()), p.success);
            say(
                ui,
                "To chat from your phone or another computer: open Devices here, \
                 click it and turn on “Chat with the assistant”.",
                p.muted,
            );
            return true;
        }
        say(ui, &format!("⚠ {}", state.text()), p.warning);
        match state {
            State::NoOllama => {
                if theme::main_button(ui, p, "Get Ollama").clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(GET_OLLAMA));
                }
                say(
                    ui,
                    "Or use the assistant on another computer of yours: turn it on in hubba \
                     there, then open Devices there, click this computer and turn on \
                     “Chat with the assistant”.",
                    p.muted,
                );
            }
            State::NoModel => {
                let command = download_command();
                ui.horizontal(|ui| {
                    let code = RichText::new(&command).monospace().color(p.text);
                    ui.label(code);
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(command.clone());
                    }
                });
                say(ui, "hubba sees by itself when it is done.", p.muted);
            }
            _ => {}
        }
        false
    }
}

fn say(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    use super::*;

    /// An Ollama that has these models.
    fn ollama_with(models: &'static str) -> Ollama {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut line, _) = server.accept().unwrap();
            let _ = line.read(&mut [0; 4096]);
            let _ = write!(
                line,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{models}",
                models.len()
            );
        });
        Ollama::new(&address, MODEL)
    }

    #[test]
    fn says_what_is_missing() {
        let have = ollama_with(r#"{"models":[{"name":"qwen3.5:9b","size":1}]}"#);
        assert_eq!(State::of(true, &have), State::Ready);
        let other = ollama_with(r#"{"models":[{"name":"qwen3.5:4b","size":1}]}"#);
        assert_eq!(State::of(true, &other), State::NoModel);
        assert!(!State::NoModel.works());

        let gone = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", gone.local_addr().unwrap());
        drop(gone);
        let gone = Ollama::new(&address, MODEL);
        assert_eq!(State::of(true, &gone), State::NotRunning);
        assert_eq!(State::of(false, &gone), State::NoOllama);
        assert!(!State::NoOllama.works());
    }
}
