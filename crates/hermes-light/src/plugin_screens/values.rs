//! What plugins store, on its way to the disk. The window's thread only puts the newest values here.
use hermes_client::screen::local::Store;
use parking_lot::Mutex;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub(super) struct Unsaved {
    waiting: Mutex<HashMap<Store, Arc<Value>>>,
    writer: Mutex<()>,
}

impl Unsaved {
    pub(super) fn put(&self, store: Store, values: Value) {
        self.waiting.lock().insert(store, Arc::new(values));
    }

    /// For a plugin that starts again before its last values are on the disk.
    pub(super) fn newest(&self, store: &Store) -> Option<Value> {
        self.waiting.lock().get(store).map(|values| (**values).clone())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.waiting.lock().is_empty()
    }

    /// Writes what waits and tells which stores took it. Only one runs at a time, so an older value never comes last.
    pub(super) fn write(&self) -> Vec<(Store, bool)> {
        let _writer = self.writer.lock();
        let batch: Vec<_> = self.waiting.lock().iter().map(|(store, values)| (store.clone(), values.clone())).collect();
        let write = |(store, values): (Store, Arc<Value>)| {
            let saved = store.set(&values).is_ok();
            let mut waiting = self.waiting.lock();
            if waiting.get(&store).is_some_and(|newest| Arc::ptr_eq(newest, &values)) {
                waiting.remove(&store);
            }
            (store, saved)
        };
        batch.into_iter().map(write).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hermes_client::screen::local;
    use serde_json::json;
    use std::prelude::v1::test;

    #[test]
    fn the_newest_values_are_written_once_and_too_many_keep_the_old_ones() {
        let app = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let folder = app.join("desktop-plugins/sample");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("plugin.js"), "fixture").unwrap();
        let store = local::discover(&app, None)[0].store("server", "profile");

        let unsaved = Unsaved::default();
        for n in 0..100 {
            unsaved.put(store.clone(), json!({"n": n}));
        }
        assert_eq!(unsaved.newest(&store).unwrap()["n"], 99, "also for a start before the write");
        assert_eq!(store.get(), json!({}));
        let saved = |results: Vec<(Store, bool)>| results.into_iter().map(|(_, saved)| saved).collect::<Vec<_>>();
        assert_eq!(saved(unsaved.write()), [true], "one write for all of them");
        assert_eq!(store.get()["n"], 99);
        assert!(unsaved.is_empty() && unsaved.newest(&store).is_none());

        // 50,000 Korean characters are 150,000 bytes.
        unsaved.put(store.clone(), json!({"n": "가".repeat(50000)}));
        assert_eq!(saved(unsaved.write()), [false]);
        assert_eq!(store.get()["n"], 99);
        assert!(unsaved.is_empty(), "it is not tried again");
        std::fs::remove_dir_all(app).unwrap();
    }
}
