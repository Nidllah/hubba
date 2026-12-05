//! The task data and everything you can do to it, without any UI.
//! Both the board UI and the agent tools (MCP) go through these functions.

use std::collections::BTreeMap;

use hubba_core::serde_json::Value;
use hubba_core::sync::Clock;
use hubba_core::time::now_unix;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Todo,
    InProgress,
    Done,
}

impl Status {
    pub const ALL: [Status; 3] = [Status::Todo, Status::InProgress, Status::Done];

    pub fn label(self) -> &'static str {
        match self {
            Status::Todo => "To do",
            Status::InProgress => "In progress",
            Status::Done => "Done",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Todo => "todo",
            Status::InProgress => "in_progress",
            Status::Done => "done",
        }
    }

    /// Accepts the forms agents and people tend to write.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().replace(['-', ' '], "_").as_str() {
            "todo" | "to_do" | "backlog" | "open" => Some(Status::Todo),
            "in_progress" | "inprogress" | "doing" | "working" | "started" | "wip" => {
                Some(Status::InProgress)
            }
            "done" | "closed" | "finished" | "complete" | "completed" => Some(Status::Done),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Low,
    #[default]
    Medium,
    High,
}

impl Priority {
    pub const ALL: [Priority; 3] = [Priority::High, Priority::Medium, Priority::Low];

    pub fn label(self) -> &'static str {
        match self {
            Priority::Low => "Low",
            Priority::Medium => "Medium",
            Priority::High => "High",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Priority::Low => "low",
            Priority::Medium => "medium",
            Priority::High => "high",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "low" | "l" => Some(Priority::Low),
            "medium" | "med" | "m" | "normal" => Some(Priority::Medium),
            "high" | "h" | "urgent" => Some(Priority::High),
            _ => None,
        }
    }
}

/// One entry in a task's note log (like comments in Jira).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub at: i64,
    /// "me" for the person, or the agent's name (e.g. "agent", "claude").
    pub author: String,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Task {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub priority: Priority,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notes: Vec<Note>,
    pub created_at: i64,
    pub updated_at: i64,
    /// Stable id that is the same on every device (the number can change if two
    /// devices both made a "T-5"). Filled in by sync; empty for brand-new tasks.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub uid: String,
    /// When and where each field was last changed (see `sync.rs`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub clocks: BTreeMap<String, Clock>,
}

impl Task {
    /// Human-friendly id, e.g. "T-12".
    pub fn key(&self) -> String {
        format!("T-{}", self.id)
    }

    pub fn touch(&mut self) {
        self.updated_at = now_unix();
    }
}

/// Everything the tasks plugin stores (saved as `tasks.json`).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Board {
    #[serde(default)]
    pub next_id: u64,
    #[serde(default)]
    pub tasks: Vec<Task>,
    /// Deleted tasks, kept so the deletion can reach other devices (and nothing is
    /// ever really lost).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted: Vec<Task>,
    /// Fields that were changed on two devices before they could sync.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<Conflict>,
}

/// One side of a [`Conflict`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Version {
    pub value: Value,
    /// Unix seconds.
    pub at: i64,
    /// Device name.
    pub name: String,
}

/// A field changed on two devices without either seeing the other's change.
/// The newest change is applied; this keeps both so a person (or agent) can choose.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Conflict {
    /// The same on every device that finds this conflict.
    pub id: String,
    /// The task's `uid`.
    pub task: String,
    /// "title", "description", "status", "priority", "tags" or "deleted".
    pub field: String,
    /// `[applied, other]`. For "deleted": `[edited, deleted]` and the task is kept.
    pub versions: [Version; 2],
    #[serde(default)]
    pub resolved: bool,
}

/// Parse "T-12", "t12", "#12" or "12".
pub fn parse_id(s: &str) -> Option<u64> {
    s.trim()
        .trim_start_matches(['T', 't', '#'])
        .trim_start_matches('-')
        .parse()
        .ok()
}

impl Board {
    pub fn create(&mut self, title: &str) -> &mut Task {
        self.next_id = self.next_id.max(self.max_id()) + 1;
        let now = now_unix();
        self.tasks.push(Task {
            id: self.next_id,
            title: title.trim().to_owned(),
            description: String::new(),
            status: Status::Todo,
            priority: Priority::Medium,
            tags: Vec::new(),
            notes: Vec::new(),
            created_at: now,
            updated_at: now,
            uid: String::new(),
            clocks: BTreeMap::new(),
        });
        self.tasks.last_mut().expect("just pushed")
    }

    pub fn get(&self, id: u64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    /// Highest number used by any task, deleted ones included (numbers aren't reused).
    pub fn max_id(&self) -> u64 {
        self.tasks
            .iter()
            .chain(&self.deleted)
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
    }

    /// Delete a task. It moves to [`Board::deleted`] so other devices learn about it.
    pub fn remove(&mut self, id: u64) -> Option<Task> {
        let i = self.tasks.iter().position(|t| t.id == id)?;
        let mut t = self.tasks.remove(i);
        t.touch();
        self.deleted.push(t.clone());
        Some(t)
    }

    pub fn by_uid(&self, uid: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| !uid.is_empty() && t.uid == uid)
    }

    /// Conflicts still waiting for a choice, for one task (by uid) or all.
    pub fn open_conflicts<'a>(
        &'a self,
        uid: Option<&'a str>,
    ) -> impl Iterator<Item = &'a Conflict> {
        self.conflicts
            .iter()
            .filter(move |c| !c.resolved && uid.is_none_or(|u| c.task == u))
    }

    pub fn has_conflict(&self, t: &Task) -> bool {
        !t.uid.is_empty() && self.open_conflicts(Some(&t.uid)).next().is_some()
    }

    /// Tasks in one column, most important and most recently changed first.
    pub fn column(&self, status: Status) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.iter().filter(|t| t.status == status).collect();
        v.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then(b.updated_at.cmp(&a.updated_at))
        });
        v
    }

    pub fn count(&self, status: Status) -> usize {
        self.tasks.iter().filter(|t| t.status == status).count()
    }
}

/// Split "rust, ui  agent" into ["rust", "ui", "agent"].
pub fn parse_tags(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s
        .split([',', ' '])
        .map(|t| t.trim().trim_start_matches('#').to_owned())
        .filter(|t| !t.is_empty())
        .collect();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_keys() {
        let mut b = Board::default();
        assert_eq!(b.create("a").id, 1);
        assert_eq!(b.create("b").key(), "T-2");
        b.remove(2);
        assert_eq!(b.create("c").id, 3, "ids are never reused");
        assert_eq!(parse_id("T-3"), Some(3));
        assert_eq!(parse_id("#3"), Some(3));
        assert_eq!(parse_id("3"), Some(3));
    }

    #[test]
    fn parse_status_and_tags() {
        assert_eq!(Status::parse("In progress"), Some(Status::InProgress));
        assert_eq!(Status::parse("doing"), Some(Status::InProgress));
        assert_eq!(parse_tags("rust, ui #agent"), vec!["rust", "ui", "agent"]);
    }
}
