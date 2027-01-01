//! Talks to Ollama, the program that runs the model on this computer.
//!
//! Only ever to this computer's own address: what the person writes and what is on their
//! boards never leaves it.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{json, Value};

use super::who;

/// Where Ollama listens unless somebody moved it.
pub const ADDRESS: &str = "http://127.0.0.1:11434";

/// How long the model stays on the graphics card after its last answer if hubba never says
/// that the chat was closed (hubba crashed, or the chat was left open).
const KEEP: &str = "10m";

/// Longest answer, in tokens. Stops a model that repeats itself.
const LONGEST: u32 = 3000;

/// The same for a form.
const LONGEST_FORM: u32 = 200;

/// Why the assistant can't be used right now.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Trouble {
    /// Ollama isn't on this computer.
    NotInstalled,
    /// Ollama isn't running.
    NoOllama,
    /// Ollama runs, but the model was never downloaded.
    NoModel,
    /// An Ollama without the model answers, and there is another one on this computer.
    WrongOllama {
        version: String,
        /// The one that answers is in WSL: Linux inside Windows.
        in_wsl: bool,
    },
    /// The person closed the chat.
    Stopped,
    Other(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInstalled => f.write_str(
                "Ollama, the program that runs the assistant, isn't installed. \
                 Settings → AI shows where to get it.",
            ),
            Self::NoOllama if system_starts_it() => write!(
                f,
                "Ollama, the program that runs the assistant, isn't running. \
                 Run this in a terminal, then try again: {START_SERVICE}"
            ),
            Self::NoOllama => f.write_str(
                "hubba tried to start Ollama, the program that runs the assistant, but it \
                 doesn't answer. Start it yourself, then try again.",
            ),
            Self::WrongOllama {
                version,
                in_wsl: true,
            } => write!(
                f,
                "The Ollama in WSL (Linux inside Windows, version {version}) answered, and it \
                 doesn't have the assistant's model. Stop it there, then try again, and hubba \
                 uses the one in Windows. This in the Linux terminal stops it for good: \
                 sudo systemctl disable --now ollama"
            ),
            Self::WrongOllama { version, .. } => write!(
                f,
                "The Ollama that answered (version {version}) doesn't have the assistant's \
                 model, but the model is on this computer. Maybe two Ollama are running. Quit \
                 Ollama, then try again."
            ),
            Self::NoModel => write!(
                f,
                "The assistant's model isn't downloaded. Run this in a terminal: {}",
                super::setup::download_command()
            ),
            Self::Stopped => f.write_str("Stopped."),
            Self::Other(why) => write!(f, "The assistant's model didn't answer: {why}"),
        }
    }
}

/// What the model answered: text, tools it wants to use, or both.
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub text: String,
    pub calls: Vec<(String, Value)>,
}

pub struct Ollama {
    address: String,
    model: String,
    agent: ureq::Agent,
}

impl Ollama {
    pub fn new(address: &str, model: &str) -> Self {
        let config = ureq::Agent::config_builder()
            // A proxy is for the internet, not for this computer.
            .proxy(None)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(3)))
            // Loading the model from a slow disk happens before the first byte.
            .timeout_recv_response(Some(Duration::from_secs(180)))
            .build();
        Self {
            address: address.to_owned(),
            model: model.to_owned(),
            agent: config.into(),
        }
    }

    fn get(&self, path: &str) -> Result<Value, Trouble> {
        let mut answer = (self.agent.get(format!("{}{path}", self.address)).call())
            .map_err(|_| Trouble::NoOllama)?;
        let text = (answer.body_mut().read_to_string()).map_err(|e| other(&e))?;
        serde_json::from_str(&text).map_err(|e| other(&e))
    }

    fn post(&self, path: &str, body: &Value) -> Result<ureq::Body, Trouble> {
        let mut answer = self
            .agent
            .post(format!("{}{path}", self.address))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .map_err(|e| match e {
                ureq::Error::Io(_) | ureq::Error::ConnectionFailed => Trouble::NoOllama,
                e => other(&e),
            })?;
        if answer.status().is_success() {
            return Ok(answer.into_body());
        }
        let missing = answer.status() == 404;
        let text = answer.body_mut().read_to_string().unwrap_or_default();
        Err(if missing {
            Trouble::NoModel
        } else {
            Trouble::Other(error_in(&text).unwrap_or(text))
        })
    }

    /// Is the model downloaded?
    pub fn has_model(&self) -> Result<(), Trouble> {
        let have = self.get("/api/tags")?;
        match named(&have, &self.model) {
            Some(_) => Ok(()),
            None => Err(self.without_model()),
        }
    }

    /// Ollama answers, but doesn't have the model: is it the right Ollama?
    fn without_model(&self) -> Trouble {
        let port = self.address.rsplit(':').next().and_then(|p| p.parse().ok());
        let in_wsl = is_installed() && port.is_some_and(who::is_in_wsl);
        if !in_wsl && !models_folder().is_some_and(|folder| is_in(&folder, &self.model)) {
            return Trouble::NoModel;
        }
        let version = self.get("/api/version").unwrap_or_default();
        let version = version["version"].as_str().unwrap_or("unknown").to_owned();
        Trouble::WrongOllama { version, in_wsl }
    }

    /// How much graphics memory (MiB) starting the model takes. 0: it is started already.
    pub fn room_needed(&self) -> Result<u64, Trouble> {
        let have = self.get("/api/tags")?;
        let size = (named(&have, &self.model))
            .and_then(|m| m["size"].as_u64())
            .ok_or_else(|| self.without_model())?;
        let running = self.get("/api/ps")?;
        if named(&running, &self.model).is_some() {
            return Ok(0);
        }
        // Ollama makes room by itself where another of its models is now.
        let taken_back: u64 = (running["models"].as_array().into_iter().flatten())
            .filter_map(|m| m["size_vram"].as_u64())
            .sum();
        // The conversation needs some room too, beside the model.
        Ok((size + (1 << 30)).saturating_sub(taken_back) >> 20)
    }

    /// Put the model on the graphics card. `room`: how many tokens it can keep in mind.
    pub fn load(&self, room: u32) -> Result<(), Trouble> {
        let body = json!({"model": self.model, "keep_alive": KEEP, "options": {"num_ctx": room}});
        let mut done = self.post("/api/generate", &body)?;
        done.read_to_string().map_err(|e| other(&e))?;
        Ok(())
    }

    /// Take the model off the graphics card, now.
    pub fn unload(&self) -> Result<(), Trouble> {
        let body = json!({"model": self.model, "keep_alive": 0});
        let mut done = self.post("/api/generate", &body)?;
        done.read_to_string().map_err(|e| other(&e))?;
        Ok(())
    }

    /// Ask the model to go on with the conversation. `word` gets the text as it is written.
    /// Setting `stop` ends it at the next word (Ollama stops when nobody listens).
    pub fn chat(
        &self,
        messages: &[Value],
        tools: &[Value],
        room: u32,
        stop: &AtomicBool,
        word: impl FnMut(&str),
    ) -> Result<Answer, Trouble> {
        let body = json!({
            "model": self.model, "messages": messages, "tools": tools, "stream": true,
            "think": false, "keep_alive": KEEP,
            "options": {"num_ctx": room, "temperature": 0.2, "num_predict": LONGEST},
        });
        self.ask(&body, stop, word)
    }

    /// Let the model fill in a form (a JSON schema) about what is in `messages`.
    pub fn fill_in(
        &self,
        form: &Value,
        messages: &[Value],
        room: u32,
        stop: &AtomicBool,
    ) -> Result<Value, Trouble> {
        let body = json!({
            "model": self.model, "messages": messages, "format": form, "stream": true,
            "think": false, "keep_alive": KEEP,
            "options": {"num_ctx": room, "temperature": 0, "num_predict": LONGEST_FORM},
        });
        let answer = self.ask(&body, stop, |_| {})?;
        serde_json::from_str(&answer.text).map_err(|e| other(&e))
    }

    fn ask(
        &self,
        body: &Value,
        stop: &AtomicBool,
        mut word: impl FnMut(&str),
    ) -> Result<Answer, Trouble> {
        let body = self.post("/api/chat", body)?;
        let mut answer = Answer::default();
        for line in BufReader::new(body.into_reader()).lines() {
            if stop.load(Ordering::Relaxed) {
                return Err(Trouble::Stopped);
            }
            let line = line.map_err(|e| other(&e))?;
            if line.trim().is_empty() {
                continue;
            }
            if let Some(why) = error_in(&line) {
                return Err(Trouble::Other(why));
            }
            let part: Value = serde_json::from_str(&line).map_err(|e| other(&e))?;
            let message = &part["message"];
            if let Some(text) = message["content"].as_str().filter(|t| !t.is_empty()) {
                answer.text.push_str(text);
                word(text);
            }
            for call in message["tool_calls"].as_array().into_iter().flatten() {
                let call = &call["function"];
                let name = call["name"].as_str().unwrap_or_default().to_owned();
                answer.calls.push((name, arguments(&call["arguments"])));
            }
            if part["done"] == true {
                return Ok(answer);
            }
        }
        Err(Trouble::Other("it stopped in the middle".into()))
    }
}

/// Some models send the arguments as text with JSON in it. Always gives an object.
fn arguments(v: &Value) -> Value {
    let v = match v {
        Value::String(s) => serde_json::from_str(s).unwrap_or_default(),
        v => v.clone(),
    };
    if v.is_object() {
        v
    } else {
        json!({})
    }
}

fn other(e: &impl ToString) -> Trouble {
    Trouble::Other(e.to_string())
}

fn error_in(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    Some(v.get("error")?.as_str()?.to_owned())
}

fn named<'a>(list: &'a Value, model: &str) -> Option<&'a Value> {
    list["models"]
        .as_array()?
        .iter()
        .find(|m| m["name"] == model)
}

/// Is Ollama on this computer?
pub fn is_installed() -> bool {
    program().is_some()
}

/// Where its installer puts it, else wherever the system finds it.
fn program() -> Option<PathBuf> {
    let name = format!("ollama{}", std::env::consts::EXE_SUFFIX);
    let usual = std::env::var_os("LOCALAPPDATA").map(|d| Path::new(&d).join("Programs/Ollama"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    // An app started from the desktop may not have this one in its PATH.
    let local = cfg!(unix).then(|| PathBuf::from("/usr/local/bin"));
    let folders = usual.into_iter().chain(std::env::split_paths(&path));
    folders
        .chain(local)
        .map(|folder| folder.join(&name))
        .find(|p| p.is_file())
}

/// Where Ollama in this system keeps its models, unless the person moved them in a way
/// that only Ollama knows.
fn models_folder() -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("OLLAMA_MODELS").filter(|f| !f.is_empty()) {
        return Some(folder.into());
    }
    let dirs = directories::BaseDirs::new()?;
    Some(dirs.home_dir().join(".ollama/models"))
}

/// Is this model downloaded to that folder?
fn is_in(models: &Path, model: &str) -> bool {
    let (name, size) = model.split_once(':').unwrap_or((model, "latest"));
    (models.join("manifests/registry.ollama.ai/library"))
        .join(name)
        .join(size)
        .is_file()
}

/// What starts Ollama where it belongs to the system.
pub const START_SERVICE: &str = "sudo systemctl start ollama";

/// On Linux Ollama's installer makes it a service, with a user and models of its own. Only
/// an administrator can start that one.
pub fn system_starts_it() -> bool {
    const PLACES: [&str; 3] = [
        "/etc/systemd/system",
        "/usr/lib/systemd/system",
        "/lib/systemd/system",
    ];
    cfg!(target_os = "linux")
        && (PLACES.iter()).any(|p| Path::new(p).join("ollama.service").exists())
}

/// A way to start Ollama.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Way {
    /// Let Ollama's own command start its app.
    App,
    /// Run only the part that answers, for when there is no app or it doesn't start.
    Server,
}

/// Start Ollama in the background, with the person's settings (such as where the models
/// are). It may take a while before it answers.
pub fn start(way: Way) -> Result<(), Trouble> {
    let program = program().ok_or(Trouble::NotInstalled)?;
    if system_starts_it() {
        return Err(Trouble::NoOllama);
    }
    let mut command = Command::new(program);
    // Nothing to read: Ollama itself would keep a pipe open for as long as it runs.
    quietly(&mut command)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match way {
        // On Windows and macOS every command of Ollama's starts the app, without a window,
        // when nothing answers. It waits for that, but only five seconds.
        Way::App if cfg!(not(target_os = "linux")) => {
            let _ = command.arg("list").status();
        }
        // There is no app on Linux.
        Way::App | Way::Server => {
            // Ctrl+C in a terminal hubba was started from isn't for Ollama.
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
            let mut server = command.arg("serve").spawn().map_err(|e| other(&e))?;
            // It goes on when the chat or hubba is closed, like the app. Somebody has to
            // wait for it, or Linux keeps what is left of it once it ends.
            let _ = std::thread::Builder::new()
                .name("ollama".into())
                .stack_size(64 << 10)
                .spawn(move || server.wait());
        }
    }
    Ok(())
}

/// Without a black window that flashes by.
fn quietly(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Free graphics memory in MiB, on the card with most of it. `None`: can't tell (only
/// Nvidia's driver has a program that answers).
pub fn free_graphics_memory() -> Option<u64> {
    let out = quietly(&mut Command::new("nvidia-smi"))
        .args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"])
        .output();
    let out = out.ok().filter(|o| o.status.success())?;
    most_free(&String::from_utf8_lossy(&out.stdout))
}

fn most_free(lines: &str) -> Option<u64> {
    lines.lines().filter_map(|l| l.trim().parse().ok()).max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_free_memory() {
        assert_eq!(most_free("812\r\n10240\r\n"), Some(10240));
        assert_eq!(most_free("[N/A]\n"), None);
    }

    #[test]
    fn finds_a_downloaded_model() {
        let dir = std::env::temp_dir().join(format!("hubba-models-{}", std::process::id()));
        let library = dir.join("manifests/registry.ollama.ai/library/qwen3.5");
        std::fs::create_dir_all(&library).unwrap();
        std::fs::write(library.join("9b"), "{}").unwrap();
        assert!(is_in(&dir, "qwen3.5:9b"));
        assert!(!is_in(&dir, "qwen3.5:4b"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn says_which_ollama_lacks_the_model() {
        let text = |in_wsl| {
            let version = "0.5.1".to_owned();
            Trouble::WrongOllama { version, in_wsl }.to_string()
        };
        assert!(text(true).contains("in WSL") && text(true).contains("0.5.1"));
        assert!(!text(false).contains("WSL") && text(false).contains("0.5.1"));
    }

    #[test]
    fn arguments_as_text_or_not() {
        assert_eq!(arguments(&json!("{\"a\":1}")), json!({"a": 1}));
        assert_eq!(arguments(&json!({"a": 1})), json!({"a": 1}));
        assert_eq!(arguments(&json!("nonsense")), json!({}));
        assert_eq!(arguments(&Value::Null), json!({}));
        assert_eq!(arguments(&json!([1])), json!({}));
    }
}
