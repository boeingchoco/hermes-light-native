//! A file of its own: these tests need all the places of the process for themselves.
use hermes_plugin_host::Worker;
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

const EXE: &str = env!("CARGO_BIN_EXE_hermes-light-native");
const PLUGIN: &str = "export default {id:'test',defaultEnabled:true,register(){}}";

fn launch() -> (Worker, Receiver<()>) {
    let (tx, rx) = mpsc::channel();
    let config = serde_json::json!({"id":"test"});
    (Worker::launch(Path::new(EXE), PLUGIN.into(), config, move |_| tx.send(()).is_ok()).unwrap(), rx)
}

#[test]
fn a_rescan_with_all_places_taken_starts_every_plugin_again() {
    let mut running: Vec<_> = (0..12).map(|_| launch()).collect();
    for (_, frames) in &running {
        frames.recv_timeout(Duration::from_secs(13)).unwrap();
    }
    // What a file declares can be read meanwhile.
    let found = hermes_plugin_host::inspect(Path::new(EXE), PLUGIN.into()).unwrap();
    assert_eq!(found.id.as_deref(), Some("test"));
    assert!(found.enabled);
    // As a rescan does it: the new ones ask while the old ones still end.
    running.clear();
    running.extend((0..12).map(|_| launch()));
    for (_, frames) in &running {
        frames.recv_timeout(Duration::from_secs(13)).unwrap();
    }
}
