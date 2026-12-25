//! The list of the installed plugins, and which answers about it still count.

use crate::server::explain;
use hermes_client::Error;
use hermes_client::plugins::Plugin;

#[derive(Default)]
pub enum Load<T> {
    #[default]
    Waiting,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(value) => Some(value),
            _ => None,
        }
    }
}

/// The rows of the agent in use.
#[derive(Default)]
pub struct Listing {
    pub rows: Load<Vec<Plugin>>,
    /// Why the rows on the screen could not be read again.
    pub old: Option<String>,
    /// Counts what makes an answer that is still on its way worthless.
    changes: usize,
}

/// When a list was asked for. It goes back in with the answer.
#[derive(Clone, Copy)]
pub struct Asked(usize);

impl Listing {
    pub fn ask(&self) -> Asked {
        Asked(self.changes)
    }

    /// Whether something was changed since. The gateway can have read the list before that.
    pub fn is_late(&self, asked: Asked) -> bool {
        asked.0 != self.changes
    }

    /// The rows of another agent are wanted.
    pub fn clear(&mut self) {
        *self = Self { changes: self.changes + 1, ..Self::default() };
    }

    /// The gateway has answered to a change.
    pub fn changed(&mut self) {
        self.changes += 1;
    }

    /// What is on the screen stays there when the answer is a failure.
    pub fn set(&mut self, answer: Result<Vec<Plugin>, Error>) {
        match answer {
            Ok(rows) => {
                self.rows = Load::Ready(rows.into_iter().filter(Plugin::is_listed).collect());
                self.old = None;
            }
            Err(error) if self.rows.ready().is_none() => self.rows = Load::Failed(explain(&error)),
            Err(error) => self.old = Some(explain(&error)),
        }
    }

    /// One row as the gateway has it now. Without its place in the list, the list has to be read again.
    pub fn put(&mut self, row: Option<Plugin>) -> bool {
        let Load::Ready(rows) = &mut self.rows else { return true };
        match row.and_then(|new| Some((rows.iter_mut().find(|old| old.id() == new.id())?, new))) {
            Some((old, new)) => *old = new,
            None => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hermes_client::plugins::Status;
    use std::prelude::v1::test;

    fn row(status: Status) -> Plugin {
        Plugin { name: "a".into(), status, ..Plugin::default() }
    }

    #[test]
    fn an_answer_from_before_a_change_does_not_count() {
        let mut list = Listing::default();
        list.set(Ok(vec![row(Status::Disabled)]));
        // The list is on its way while the plugin is switched on.
        let asked = list.ask();
        assert!(!list.is_late(asked));
        list.changed();
        assert!(list.put(Some(row(Status::Enabled))));
        assert!(list.is_late(asked) && !list.is_late(list.ask()));

        // Away to another agent and back: what was asked before that is old as well.
        let asked = list.ask();
        list.clear();
        assert!(list.is_late(asked) && list.rows.ready().is_none());
    }

    #[test]
    fn rows_that_could_not_be_read_again_say_so() {
        let mut list = Listing::default();
        list.set(Err(Error::Invalid("no".into())));
        assert!(matches!(list.rows, Load::Failed(_)) && list.old.is_none());
        list.set(Ok(vec![row(Status::Enabled)]));
        list.set(Err(Error::Invalid("no".into())));
        assert!(list.rows.ready().is_some_and(|rows| rows.len() == 1) && list.old.is_some());
        list.set(Ok(vec![]));
        assert!(list.old.is_none());
    }

    #[test]
    fn a_row_without_a_place_needs_the_whole_list() {
        let mut list = Listing::default();
        assert!(list.put(Some(row(Status::Enabled))));
        list.set(Ok(vec![row(Status::Disabled)]));
        assert!(!list.put(None) && !list.put(Some(Plugin { name: "b".into(), ..Plugin::default() })));
        assert!(list.put(Some(row(Status::Enabled))));
        assert!(list.rows.ready().unwrap()[0].is_enabled());
    }
}
