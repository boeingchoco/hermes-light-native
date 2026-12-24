use super::*;

#[test]
fn reject_frames_before_allocating() {
    for n in [0, LIMIT + 1, u32::MAX as usize] {
        let header = (n as u32).to_le_bytes();
        assert_eq!(read(&mut &header[..], LIMIT).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
    assert!(read(&mut &[1, 0, 0, 0][..], LIMIT).is_err());
    assert!(write(&mut Vec::new(), &[1, 2], 1).is_err());
    let mut buf = Vec::new();
    write(&mut buf, b"ok", 2).unwrap();
    assert_eq!(read(&mut &buf[..], 2).unwrap(), b"ok");
}

#[test]
fn release_bundle_matches_manifest() {
    assert_eq!(hash(BUNDLE.as_bytes()), include_str!("../js/bundle.sha256").trim());
}

use serde_json::json;

#[test]
fn malformed_trees_and_unbounded_timers_are_rejected() {
    let node = json!({"id":1,"tag":"p"});
    let mut tree = json!({"id":2,"tag":"root","children":[node,node]});
    assert!(Frame::parse(&json!({"tree":tree}).to_string().into_bytes()).is_err());
    for i in 3..50 {
        tree = json!({"id":i,"tag":"div","children":[tree]});
    }
    assert!(Frame::parse(&json!({"tree":tree}).to_string().into_bytes()).is_err());
    assert!(Frame::parse(br#"{"next":-1}"#).is_err());
}

#[test]
fn denies_other_modules_globals_and_runaways() {
    for body in [
        "import 'os'",
        "import 'node:fs'",
        "import './react'",
        "import 'file:///test'",
        "import 'https://invalid.test/x'",
        "new ArrayBuffer(120000000)",
        "while(true){}",
    ] {
        let src = format!("{body}; export default {{id:'x',register(){{}}}}");
        assert!(Engine::new(&src, r#"{"id":"x"}"#).is_err(), "{body}");
    }
    let e = Engine::new(r#"
            import React from 'react'
            import {defineStatus} from '@hermes/plugin-sdk/status'
            if (['process','Deno','os','std','require','fetch','WebSocket','XMLHttpRequest'].some(k=>k in globalThis)) throw Error()
            export default defineStatus({id:'x',label:await Promise.resolve('Ready')})
        "#, r#"{"id":"x"}"#).unwrap();
    let out = e.step("{}").unwrap();
    assert!(out.contains("Ready"));
    assert!(Frame::parse(out.as_bytes()).unwrap().tree.is_some());
}
#[test]
fn source_and_config_limits_apply_before_spawn() {
    for (source, config) in [("a".repeat(MAX_SOURCE + 1), json!({})), ("x".into(), json!("b".repeat(LIMIT)))] {
        let err = Worker::launch(std::path::Path::new("unused"), source, config, |_| true).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
}
