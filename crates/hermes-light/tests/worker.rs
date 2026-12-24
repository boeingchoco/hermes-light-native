use hermes_plugin_host::{Event, Worker};
use std::{path::Path, sync::mpsc, time::Duration};

#[test]
fn child_responds_and_is_reaped_on_shutdown_or_timeout() {
    for body in ["", "const loop=()=>{queueMicrotask(loop)};loop()"] {
        let (tx, rx) = mpsc::channel();
        let src = format!("export default {{id:'test',register(){{{body}}}}}");
        let worker = Worker::launch(
            Path::new(env!("CARGO_BIN_EXE_hermes-light-native")),
            src,
            serde_json::json!({"id":"test"}),
            move |frame| tx.send(frame).is_ok(),
        )
        .unwrap();
        if body.is_empty() {
            assert!(rx.recv_timeout(Duration::from_secs(13)).unwrap().tree.is_some());
            worker.send(Event::Tick).unwrap();
            drop(worker);
            for _ in rx.iter() {}
        } else {
            assert!(matches!(rx.recv_timeout(Duration::from_secs(13)), Err(mpsc::RecvTimeoutError::Disconnected)));
        }
    }
}

#[cfg(unix)]
#[test]
fn a_child_that_never_reads_stdin_cannot_block_the_watchdog() {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::write(&path, "#!/bin/sh\nexec /bin/sleep 30\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let (tx, rx) = mpsc::channel();
    let _worker =
        Worker::launch(&path, "x".repeat(1 << 20), serde_json::json!({}), move |frame| tx.send(frame).is_ok()).unwrap();
    assert!(matches!(rx.recv_timeout(Duration::from_secs(13)), Err(mpsc::RecvTimeoutError::Disconnected)));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn typing_coalesces_and_close_survives_a_full_queue() {
    let (tx, rx) = mpsc::channel();
    let src = r#"
        import React from 'react'
        export default {id:'test', register(ctx){
            ctx.register({id:'x',area:'settings.plugins',render:()=>{
                const [value,set]=React.useState('')
                return React.createElement('input',{value,onChange:e=>set(e.target.value)})
            }})
        }}
    "#;
    let worker = Worker::launch(
        Path::new(env!("CARGO_BIN_EXE_hermes-light-native")),
        src.to_owned(),
        serde_json::json!({"id":"test"}),
        move |frame| tx.send(frame).is_ok(),
    )
    .unwrap();
    let id = rx.recv_timeout(Duration::from_secs(12)).unwrap().tree.unwrap().children[0].children[0].id;
    for n in 0..1000 {
        worker.send(Event::Change { id, value: n.into() }).unwrap();
    }
    loop {
        let frame = rx.recv_timeout(Duration::from_secs(4)).unwrap();
        if frame.tree.is_some_and(|t| t.children[0].children[0].props["value"] == 999) {
            break;
        }
    }
    for _ in 0..512 {
        let _ = worker.send(Event::Click { id });
    }
    drop(worker);
    while rx.recv_timeout(Duration::from_secs(3)).is_ok() {}
    assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
}
