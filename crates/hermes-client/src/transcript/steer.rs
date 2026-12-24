//! Words sent into the running turn. The server has no id for them and sends no event with them, so their
//! stored row can only be told by what it says and by its place.

use super::{Transcript, text};
use crate::model::{Change, Delivery, Row, RowKind};
use serde::{Deserialize, Serialize};

/// The place in the chat where words for the running turn were sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    /// The newest stored row that was loaded then.
    after: i64,
    /// How often the same words were on their way already.
    same: usize,
}

/// How often `body` has `words` as whole lines. The server joins several remarks to one row.
fn times(body: &str, words: &str) -> usize {
    let (body, words): (Vec<_>, Vec<_>) = (body.lines().collect(), words.lines().collect());
    body.windows(words.len().max(1)).filter(|lines| *lines == words).count()
}

/// The words as they are stored, without the space around them.
fn stored(words: &str) -> String {
    text::user(words.trim(), None, vec![], true).text
}

impl Transcript {
    /// Ask before [`Self::local_steer`].
    pub fn mark(&self, words: &str) -> Mark {
        let words = stored(words);
        let live = self.rows.iter().skip(self.keys.len());
        let same = live.filter(|row| matches!(&row.kind, RowKind::User(u) if u.steer && times(&u.text, &words) > 0));
        let after = self.raw.iter().filter_map(|row| row["id"].as_i64()).max();
        Mark { after: after.unwrap_or_default(), same: same.count() }
    }

    /// The server stored these words after `mark`, whatever became of its answer.
    pub fn has_steer(&self, words: &str, mark: Mark) -> bool {
        let words = stored(words);
        let found = |row: &Row| match &row.kind {
            // A prompt has an id. A redirect is stored like one, but without.
            RowKind::User(u) if u.submission_id.is_none() && self.stored_id(row.id) > Some(mark.after) => {
                times(&u.text, &words)
            }
            _ => 0,
        };
        self.rows.iter().take(self.keys.len()).map(found).sum::<usize>() > mark.same
    }

    /// Draws words that go into the running turn. `id` is only known here.
    pub fn local_steer(&mut self, id: &str, words: &str) -> Vec<Change> {
        self.turn.steered = true;
        let at = self.turn_end();
        self.draw_sending(id, text::user(words, Some(id), vec![], true), at)
    }

    /// The server took them. From now on they are like the words of any other client.
    pub fn local_steered(&mut self, id: &str) -> Vec<Change> {
        let Some(index) = self.find_user(id) else { return vec![] };
        if let RowKind::User(user) = &mut self.rows[index].kind {
            user.delivery = Delivery::Sent;
            user.submission_id = None;
        }
        vec![Change::Update { index }]
    }
}
