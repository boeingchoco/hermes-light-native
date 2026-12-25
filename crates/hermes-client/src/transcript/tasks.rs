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

    /// The tasks on the screen that are not over as far as is known. Only chats of apps get events about them, not
    /// those of Telegram and the like, and none tells what happened before the chat was opened. So the server has
    /// to be asked, for [`Self::list_tasks`].
    pub fn open_tasks(&self) -> Vec<String> {
        let of = |kind: &RowKind| if let RowKind::Tool(tool) = kind { tool.tasks.clone() } else { Vec::new() };
        let mut open = Vec::from_iter(self.rows.iter().flat_map(|row| of(&row.kind)));
        open.retain(|id| self.tasks.get(id) != Some(&Task::Done));
        open
    }

    /// Takes in the answer to `subagent.list`, which has the tasks that are not over yet. `asked` is what
    /// [`Self::open_tasks`] gave before: a task that began since can be missing for another reason.
    pub fn list_tasks(&mut self, asked: Vec<String>, answer: &Value) {
        let rows = array(&answer["subagents"]);
        for id in asked {
            let listed = rows.iter().find(|row| field(row, "subagent_id") == Some(&id));
            let task = listed.map_or(Task::Done, |row| Task::of(&row["status"]));
            // An event can have told the end meanwhile.
            if self.tasks.get(&id) != Some(&Task::Done) {
                self.tasks.insert(id, task);
            }
        }
    }

    /// How far the tasks of this call are. Nothing for a single one, or while it is not known of all of them.
    pub fn tasks(&self, tool: &ToolRow) -> Option<Tasks> {
        let mut tasks = Tasks { all: tool.tasks.len(), ..Tasks::default() };
        if tasks.all < 2 {
            return None;
        }
        for id in &tool.tasks {
            match self.tasks.get(id)? {
                Task::Waiting => tasks.waiting += 1,
                Task::Running => tasks.running += 1,
                Task::Done => tasks.done += 1,
            }
        }
        Some(tasks)
    }
}
