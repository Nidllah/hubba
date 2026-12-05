//! The task data and everything you can do to it, without any UI.
//! Both the board UI and the agent tools (MCP) go through these functions.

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
        self.next_id = self
            .next_id
            .max(self.tasks.iter().map(|t| t.id).max().unwrap_or(0))
            + 1;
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
        });
        self.tasks.last_mut().expect("just pushed")
    }

    pub fn get(&self, id: u64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    pub fn remove(&mut self, id: u64) -> Option<Task> {
        let i = self.tasks.iter().position(|t| t.id == id)?;
        Some(self.tasks.remove(i))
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
