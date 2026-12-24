//! `hubba new-plugin <name>`: start your own plugin from a working template, and
//! `hubba install-plugin <file.wasm>`: check a built plugin and put it in `my-plugins`.

use std::path::{Path, PathBuf};

use hubba_core::PluginContext;

/// `"Home Assistant"` → `home_assistant`. `None` if nothing usable is left.
pub fn plugin_id(name: &str) -> Option<String> {
    let mut id = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c.to_ascii_lowercase());
        } else if !id.ends_with('_') && !id.is_empty() {
            id.push('_');
        }
    }
    let id = id
        .trim_end_matches('_')
        .chars()
        .take(32)
        .collect::<String>();
    id.starts_with(|c: char| c.is_ascii_lowercase())
        .then_some(id)
}

/// The `hubba-plugin` dependency line: the same version as this hubba when it is a
/// release (so the template always builds the way this hubba runs it).
fn sdk_dependency() -> String {
    let repo = crate::updater::repo_url();
    match crate::updater::current_build() {
        Some(b) => format!("hubba-plugin = {{ git = \"{repo}\", tag = \"build-{b}\" }}"),
        None => format!("hubba-plugin = {{ git = \"{repo}\" }}"),
    }
}

/// Create `<parent>/<id>/` with a plugin that builds and runs as it is.
pub fn scaffold(name: &str, parent: &Path) -> Result<PathBuf, String> {
    let id = plugin_id(name).ok_or_else(|| {
        format!("`{name}` can't be a plugin name: use letters, starting with one (e.g. weather)")
    })?;
    let dir = parent.join(&id);
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    let title = name.trim();
    let files = [
        ("Cargo.toml", cargo_toml(&id)),
        ("src/lib.rs", lib_rs(&id, title)),
        ("README.md", readme(&id, title)),
        (".gitignore", "target/\n".to_owned()),
    ];
    for (file, text) in files {
        let path = dir.join(file);
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(dir)
}

fn cargo_toml(id: &str) -> String {
    format!(
        r#"[package]
name = "{id}"
version = "0.1.0"
edition = "2021"
publish = false

# A hubba plugin is a library that becomes one .wasm file.
[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
{sdk}
serde = {{ version = "1", features = ["derive"] }}

[profile.release]
opt-level = 3
lto = true
codegen-units = 1
strip = true
panic = "abort"

# Its own workspace, apart from anything around it.
[workspace]
"#,
        sdk = sdk_dependency()
    )
}

fn lib_rs(id: &str, title: &str) -> String {
    TEMPLATE
        .replace("__ID__", id)
        .replace("__TITLE__", &title.replace('"', "'"))
        .replace("__TYPE__", &type_name(id))
        .replace("__ICON__", &id[..1].to_ascii_uppercase())
}

/// `home_assistant` → `HomeAssistant`.
fn type_name(id: &str) -> String {
    id.split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or_else(String::new, |f| {
                f.to_ascii_uppercase().to_string() + c.as_str()
            })
        })
        .collect()
}

const TEMPLATE: &str = r#"//! __TITLE__: a hubba plugin.
//!
//! Build: cargo build --release --target wasm32-unknown-unknown
//! Install: hubba install-plugin target/wasm32-unknown-unknown/release/__ID__.wasm
//! Guide: https://github.com/Nidllah/hubba/blob/main/examples/plugins/README.md

use hubba_plugin::{args, json, register, Info, JsonStore, Plugin, Tool, ToolResult, Ui, Value};
use serde::{Deserialize, Serialize};

/// Everything the plugin saves. `#[serde(default)]` keeps old files loading after you
/// add a field.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Data {
    items: Vec<String>,
}

pub struct __TYPE__ {
    data: JsonStore<Data>,
    /// What is typed in the field on the page (not saved).
    draft: String,
}

impl Plugin for __TYPE__ {
    fn info() -> Info {
        Info {
            // Never change the id: it names the data folder and the tools.
            id: "__ID__",
            name: "__TITLE__",
            // A letter or a symbol, shown in the sidebar.
            icon: "__ICON__",
            description: "What this plugin does, in one sentence.",
            guide: "How an AI should use the tools, in short sentences.",
            ..Info::default()
        }
    }

    fn new() -> Self {
        Self {
            data: JsonStore::open("data.json"),
            draft: String::new(),
        }
    }

    fn refresh(&mut self) {
        self.data.reload_if_changed();
    }

    fn tools(&self) -> Vec<Tool> {
        vec![
            Tool::new(
                "add",
                "Add an item. Returns all items.",
                json!({
                    "type": "object",
                    "properties": {"text": {"type": "string", "description": "The item"}},
                    "required": ["text"]
                }),
            ),
            Tool::new("list", "All items.", json!({"type": "object", "properties": {}})),
        ]
    }

    fn call_tool(&mut self, name: &str, args: Value) -> ToolResult {
        match name {
            "add" => {
                let text = args::required_str(&args, "text")?.trim().to_owned();
                if text.is_empty() {
                    return Err("the text is empty".into());
                }
                // Change data only in here, from what `d` holds: an AI and the window may
                // save at the same time.
                self.data.update(|d| d.items.push(text));
                Ok(json!(self.data.get().items))
            }
            "list" => Ok(json!(self.data.get().items)),
            _ => Err(format!("unknown tool: {name}")),
        }
    }

    fn ui(&mut self, ui: &mut Ui) {
        ui.heading("__TITLE__");
        ui.row(|ui| {
            ui.text_input("New item…", &mut self.draft);
            let enter = ui.enter_pressed();
            if (ui.primary_button("Add") || enter) && !self.draft.trim().is_empty() {
                let text = std::mem::take(&mut self.draft);
                let _ = self.call_tool("add", json!({ "text": text }));
            }
        });
        ui.space(8.0);
        for item in &self.data.get().items {
            ui.card(|ui| ui.label(item));
        }
    }
}

register!(__TYPE__);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_list() {
        let mut p = __TYPE__::new();
        p.call_tool("add", json!({"text": "first"})).unwrap();
        assert_eq!(p.call_tool("list", json!({})).unwrap(), json!(["first"]));
    }
}
"#;

fn readme(id: &str, title: &str) -> String {
    format!(
        "# {title}\n\nTODO: what it is for, in two or three sentences. hubba shows this text, and the \
         first three PNG or JPEG pictures below, to people before they install it from GitHub.\n\n\
         ## Build it\n\n\
         Once: `rustup target add wasm32-unknown-unknown`\n\n\
         Test: `cargo test`\n\n\
         Build and install (the open hubba picks it up within a second):\n\n\
         ```\ncargo build --release --target wasm32-unknown-unknown\n\
         hubba install-plugin target/wasm32-unknown-unknown/release/{id}.wasm\n```\n\n\
         Guide: https://github.com/Nidllah/hubba/blob/main/examples/plugins/README.md\n"
    )
}

/// Check that `file` is a working plugin, then copy it into `my-plugins` as `<id>.wasm`
/// (replacing an older version). Returns what to tell the user.
pub fn install(file: &Path, data_dir: &Path) -> Result<String, String> {
    if !file.exists() {
        return Err(format!(
            "there is no file {}. Did the build succeed?",
            file.display()
        ));
    }
    // Started in a scratch folder, so checking it touches none of the user's data.
    let scratch = std::env::temp_dir().join(format!("hubba-check-{}", std::process::id()));
    let checked = hubba_wasm::WasmPlugin::load(file, &PluginContext::new(&scratch));
    let _ = std::fs::remove_dir_all(&scratch);
    let plugin = checked.map_err(|e| format!("{} is not a working plugin: {e}", file.display()))?;
    let id = hubba_core::Plugin::id(&plugin);
    if ["tasks", "devices"].contains(&id) {
        return Err(format!(
            "the id `{id}` belongs to a built-in plugin: pick another"
        ));
    }
    let folder = hubba_wasm::folder(data_dir);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let target = folder.join(format!("{id}.wasm"));
    let tmp = folder.join(format!(".{id}.wasm.tmp"));
    std::fs::copy(file, &tmp)
        .and_then(|_| std::fs::rename(&tmp, &target))
        .map_err(|e| format!("{}: {e}", target.display()))?;
    // Built by hand now, so it is no longer the one from GitHub.
    let was = match hubba_wasm::install::release(id, data_dir) {
        Some(repo) => format!(
            " It replaces the one from github.com/{}, which won't be updated any more.",
            repo.name
        ),
        None => String::new(),
    };
    Ok(format!(
        "Installed {} ({id}) as {}. An open hubba picks it up within a second.{was}",
        hubba_core::Plugin::name(&plugin),
        target.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_from_names() {
        assert_eq!(plugin_id("Weather").as_deref(), Some("weather"));
        assert_eq!(
            plugin_id(" Home Assistant! ").as_deref(),
            Some("home_assistant")
        );
        assert_eq!(plugin_id("2fast"), None);
        assert_eq!(plugin_id("!!"), None);
        assert_eq!(type_name("home_assistant"), "HomeAssistant");
    }

    #[test]
    fn scaffold_writes_a_plugin_and_install_checks_files() {
        let dir = std::env::temp_dir().join(format!("hubba-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = scaffold("Reading list", &dir).unwrap();
        let lib = std::fs::read_to_string(p.join("src/lib.rs")).unwrap();
        assert!(lib.contains("id: \"reading_list\"") && lib.contains("register!(ReadingList);"));
        assert!(!lib.contains("__"));
        assert!(scaffold("Reading list", &dir).is_err());

        let data = dir.join("data");
        let missing = install(&dir.join("not-built.wasm"), &data).unwrap_err();
        assert!(missing.contains("Did the build succeed?"), "{missing}");
        let bad = dir.join("bad.wasm");
        std::fs::write(&bad, b"nope").unwrap();
        assert!(install(&bad, &data).is_err());
        let good = dir.join("testkit-build.wasm");
        std::fs::write(
            &good,
            include_bytes!("../../hubba-wasm/tests/fixtures/testkit-api1.wasm"),
        )
        .unwrap();
        let msg = install(&good, &data).unwrap();
        assert!(msg.contains("Testkit"), "{msg}");
        assert!(hubba_wasm::folder(&data).join("testkit.wasm").exists());
    }
}
