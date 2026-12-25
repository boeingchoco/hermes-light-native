//! What became of the tasks of a `delegate_task` call. They go on after the call has ended, and from v1.1.1 on a
//! gateway lets those that are too many at once wait for a free place.

use super::{Transcript, array, field};
use crate::model::{RowKind, Tasks, ToolRow};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Task {
    Waiting,
    Running,
    Done,
}

impl Task {
    fn of(status: &Value) -> Task {
        if status == "queued" { Task::Waiting } else { Task::Running }
    }
}

impl Transcript {
    /// Takes in a `subagent.*` event.
    pub(super) fn task_event(&mut self, kind: &str, p: &Value) {
        let Some(id) = field(p, "subagent_id") else { return };
        let task = match kind {
            "subagent.complete" => Task::Done,
            // A late word of a task that is over does not bring it back. Only a new start does.
            _ if kind != "subagent.start" && self.tasks.get(id) == Some(&Task::Done) => return,
            _ => Task::of(&p["status"]),
        };
        self.tasks.insert(id.into(), task);
    }

    /// Whether the chat shows a task that no event has told about. Then [`Self::list_tasks`] helps.
    pub fn has_unknown_tasks(&self) -> bool {
        let unknown = |tool: &ToolRow| tool.tasks.iter().any(|id| !self.tasks.contains_key(id));
        !self.tasks_listed && self.rows.iter().any(|row| matches!(&row.kind, RowKind::Tool(tool) if unknown(tool)))
    }

    /// Takes in the answer to `subagent.list`: the tasks that are not over yet.
    pub fn list_tasks(&mut self, answer: &Value) {
        for row in array(&answer["subagents"]) {
            if let Some(id) = field(row, "subagent_id") {
                // What an event said is newer.
                self.tasks.entry(id.into()).or_insert_with(|| Task::of(&row["status"]));
            }
        }
        self.tasks_listed = true;
    }

    /// How far the tasks of this call are. Nothing for a single one, or while it is not known of all of them.
    pub fn tasks(&self, tool: &ToolRow) -> Option<Tasks> {
        let mut tasks = Tasks { all: tool.tasks.len(), ..Tasks::default() };
        if tasks.all < 2 {
            return None;
        }
        for id in &tool.tasks {
            match self.tasks.get(id).copied().or(self.tasks_listed.then_some(Task::Done))? {
                Task::Waiting => tasks.waiting += 1,
                Task::Running => tasks.running += 1,
                Task::Done => tasks.done += 1,
            }
        }
        Some(tasks)
    }
}
