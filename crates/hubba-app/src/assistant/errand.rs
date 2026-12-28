//! What the assistant on another computer may do from a chat here with the person's other
//! devices: nothing itself. It asks this device to do it ([`Event::Use`]), so that each
//! device sees who really wants something and its own permissions count (T-145). Nobody gets
//! further through a chat than without one.
//!
//! The question to the person is made here too, from the call itself: the other computer
//! can't show one thing and do another.
//!
//! [`Event::Use`]: super::Event::Use

use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};

use hubba_core::PluginContext;
use serde_json::{json, Value};

use super::{tools, Change, Question, NO};
use crate::mcp::Server;

pub enum Told {
    /// Waits for [`Errand::answer`].
    Ask(Question),
    /// The last one: what the assistant may read, and what to show in the chat.
    Done(Result<String, String>, Option<Change>),
}

/// One thing being done here for an assistant on another computer. Dropped before the person
/// said yes, it isn't done.
pub struct Errand {
    pub told: Receiver<Told>,
    yes: Sender<bool>,
}

impl Errand {
    /// `wake` is called after everything it tells.
    pub fn start(
        data_dir: &Path,
        tool: String,
        args: Value,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let (tell, told) = mpsc::channel();
        let (yes, answer) = mpsc::channel();
        let data = PluginContext::new(data_dir);
        let started = std::thread::Builder::new()
            .name("assistant-errand".into())
            .spawn(move || {
                let ask = |question| {
                    let _ = tell.send(Told::Ask(question));
                    wake();
                    answer.recv().ok()
                };
                if let Some((result, change)) = run(&mut Server::new(&data), &tool, args, ask) {
                    let _ = tell.send(Told::Done(result, change));
                }
                drop(tell);
                wake();
            });
        if let Err(e) = started {
            eprintln!("hubba: couldn't do what the assistant asked: {e}");
        }
        Self { told, yes }
    }

    pub fn answer(&self, yes: bool) {
        let _ = self.yes.send(yes);
    }
}

type Outcome = (Result<String, String>, Option<Change>);

/// `None`: the chat was closed before the person answered.
fn run(
    server: &mut Server,
    tool: &str,
    mut args: Value,
    ask: impl Fn(Question) -> Option<bool>,
) -> Option<Outcome> {
    if !tools::is_for_devices(tool) {
        return Some((Err(format!("`{tool}` can't be used from here")), None));
    }
    match tools::question(server, tool, &mut args) {
        Ok(Some(question)) => {
            if !ask(question)? {
                return Some((Err(NO.to_owned()), None));
            }
        }
        Ok(None) => {}
        Err(e) => return Some((Err(e), None)),
    }
    if tool == "devices_list_devices" {
        return Some((devices(server), None));
    }
    let (result, change) = tools::call(server, tool, args);
    Some((result, change.map(|c| c.shown())))
}

/// The devices, without what is only this one's business (its folders and own commands).
fn devices(server: &mut Server) -> Result<String, String> {
    let mut list = server.call_tool("devices_list_devices", json!({}))?;
    list["this_computer"] = json!({"battery": list["this_computer"]["battery"]});
    Ok(list.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_device_tools_and_never_without_a_yes() {
        let dir = std::env::temp_dir().join(format!("hubba-errand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut server = Server::new(&PluginContext::new(&dir));
        let nobody = |_| panic!("nothing to ask about");
        for tool in [
            "tasks_empty_trash",
            "tasks_delete_task",
            "hubba_update_settings",
            "devices_add_script",
        ] {
            let (result, change) = run(&mut server, tool, json!({}), nobody).unwrap();
            assert!(result.is_err() && change.is_none(), "{tool}");
        }

        // One device that is connected and lets this one open links, but not run commands.
        let folder = dir.join("plugins/devices");
        std::fs::create_dir_all(&folder).unwrap();
        let id = "ab".repeat(32);
        let write =
            |file: &str, v: Value| std::fs::write(folder.join(file), v.to_string()).unwrap();
        write(
            "devices.json",
            json!({"paired": [{"id": id, "name": "Desk", "paired_at": 0}]}),
        );
        write(
            "status.json",
            json!({
                "running": true,
                "updated": hubba_core::time::now_unix(),
                "devices": [{"id": id, "name": "Desk", "paired": true, "connected": true, "address": "", "pairing": "", "pairing_code": "", "app_version": "",
                    "commands_allowed": false, "links_allowed": true}],
            }),
        );
        let mut server = Server::new(&PluginContext::new(&dir));
        let (list, _) = run(&mut server, "devices_list_devices", json!({}), nobody).unwrap();
        let list = list.unwrap();
        assert!(
            list.contains("Desk") && !list.contains("download_folder"),
            "{list}"
        );

        let lock = json!({"device": "desk", "command": "lock"});
        let (result, _) = run(&mut server, "devices_run_command", lock, nobody).unwrap();
        assert!(result.unwrap_err().contains("Desk doesn't let"));

        let sent = || std::fs::read_to_string(folder.join("outbox.json")).unwrap_or_default();
        let link = || json!({"device": "desk", "url": "https://example.com/"});
        let no = run(&mut server, "devices_open_link", link(), |_| Some(false)).unwrap();
        assert_eq!(no.0, Err(NO.to_owned()));
        assert!(run(&mut server, "devices_open_link", link(), |_| None).is_none());
        assert!(!sent().contains("example.com"));
        let yes = run(&mut server, "devices_open_link", link(), |q| {
            assert_eq!(
                (q.title.as_str(), q.about.as_str()),
                ("Open this on Desk?", "https://example.com/")
            );
            Some(true)
        });
        assert!(yes.unwrap().0.is_ok());
        assert!(sent().contains("example.com"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
