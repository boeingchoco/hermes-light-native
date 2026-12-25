use super::*;

mod browser;
mod sdk;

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
    for i in 3..60 {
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
    let e = Engine::new(
        r#"
            import React from 'react'
            import {defineStatus} from '@hermes/plugin-sdk/status'
            if (['process','Deno','os','std','require','hostRandom'].some(k=>k in globalThis)) throw Error()
            if (['fetch','WebSocket','XMLHttpRequest','hermesDesktop'].some(k=>globalThis[k]!==undefined)) throw Error()
            export default defineStatus({id:'x',label:await Promise.resolve('Ready')})
        "#,
        r#"{"id":"x"}"#,
    )
    .unwrap();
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

fn find<'a>(node: &'a Node, tag: &str, text: &str) -> Option<&'a Node> {
    fn contains(n: &Node, text: &str) -> bool {
        n.props.values().any(|v| v.as_str().is_some_and(|s| s.contains(text)))
            || n.children.iter().any(|c| contains(c, text))
    }
    if node.tag.eq_ignore_ascii_case(tag) && contains(node, text) {
        return Some(node);
    }
    node.children.iter().find_map(|c| find(c, tag, text))
}

#[test]
fn examples_use_real_hooks_and_storage() {
    fn turn(engine: &Engine, event: Value) -> Frame {
        let out = engine.step(&event.to_string()).unwrap();
        Frame::parse(out.as_bytes()).unwrap()
    }
    let hello = Engine::new(include_str!("../fixtures/hello.js"), r#"{"id":"hello-runtime"}"#).unwrap();
    let root = turn(&hello, json!({})).tree.unwrap();
    assert!(find(&root, "span", "runtime").is_some());
    assert!(find(&root, "surface", "About").is_some());
    let toggle = find(&root, "switch", "Show status").unwrap();
    let result = turn(&hello, json!({"kind":"click","id":toggle.id}));
    assert_eq!(result.storage.unwrap()["prefs"]["showChip"], false);
    assert!(find(&result.tree.unwrap(), "span", "runtime").is_none());

    let radio = Engine::new(include_str!("../fixtures/radio.js"), r#"{"id":"radio"}"#).unwrap();
    let root = turn(&radio, json!({})).tree.unwrap();
    let button = find(&root, "button", "Chillsynth").unwrap();
    let panel = turn(&radio, json!({"kind":"click","id":button.id})).tree.unwrap();
    assert!(find(&panel, "button", "EVE Radio").is_some());
    let pin = find(&panel, "button", "Pin station: Nightride").unwrap();
    let saved = turn(&radio, json!({"kind":"click","id":pin.id}));
    assert_eq!(saved.storage.unwrap()["local.favorites"][0]["name"], "Nightride");
    let field = find(&panel, "SearchField", "station").unwrap();
    let result = turn(&radio, json!({"kind":"change","id":field.id,"value":"dark"})).tree.unwrap();
    assert!(find(&result, "button", "Darksynth").is_some());
    assert!(find(&result, "button", "EVE Radio").is_none());
}

#[test]
fn reading_declarations_does_not_execute_source() {
    for (expr, enabled) in [("false", false), ("true", true), ("computed()", false)] {
        let src = format!(
            "throw Error(); const ID='test'; export default {{id:ID, defaultEnabled:{expr},capabilities:['preview.executeJavaScript']}}"
        );
        let frame = Frame::parse(Engine::inspect(&src).unwrap().as_bytes()).unwrap();
        let info = frame.declaration.unwrap();
        assert_eq!(info.id.as_deref(), Some("test"));
        assert_eq!(info.enabled, enabled);
        assert_eq!(info.capabilities.unwrap(), ["preview.executeJavaScript"]);
    }
}

#[test]
fn a_bundle_is_read_like_a_module_written_by_hand() {
    let look = |source: &str| Frame::parse(Engine::inspect(source).unwrap().as_bytes()).unwrap().declaration.unwrap();
    let info = look("var p={id:`demo`,capabilities:[],register(){}};var q;export{p as default,q};");
    assert_eq!((info.id.as_deref(), info.enabled, info.large), (Some("demo"), true, false));
    let body = "{function f(a){return a?{b:[a,1,'x']}:`${a}`}}\n";
    let head = "import{host as n,Button}from'@hermes/plugin-sdk';import*as S from\"@hermes/plugin-sdk\";";
    let tail = "export default{id:'demo',register(c){c.register({id:'a',area:'chat.empty',render:()=>S.nowhere?.()});if(Button)n.gone?.()}}";
    let long = format!("{head}{}{tail}", body.repeat((1 << 20) / body.len()));
    let info = look(&long);
    assert_eq!((info.id.as_deref(), info.large), (Some("demo"), false));
    assert!(look(&long.repeat(2)).large);
    let engine = Engine::new(&long, r#"{"id":"demo"}"#).unwrap();
    let frame = Frame::parse(engine.step("{}").unwrap().as_bytes()).unwrap();
    assert_eq!(frame.errors, Vec::<String>::new());
    assert!(["nowhere", "host.gone"].iter().all(|name| frame.missing.iter().any(|m| m == name)), "{:?}", frame.missing);
}

#[test]
fn missing_exports_do_not_kill_supported_siblings() {
    let e = Engine::new(
        r#"
        import {OtherBadge,doSomething} from '@hermes/plugin-sdk'
        import React from 'react'
        export default {id:'x',register(c){
          try{doSomething()}catch{}
          c.register({area:'statusBar.right',id:'x',render:()=>React.createElement(OtherBadge)})
        }}"#,
        r#"{"id":"x"}"#,
    )
    .unwrap();
    let f = Frame::parse(e.step("{}").unwrap().as_bytes()).unwrap();
    assert!(f.missing.contains(&"OtherBadge".into()) && f.missing.contains(&"doSomething".into()));
}

#[test]
fn calls_reenter_only_by_their_own_reply_and_events_are_opt_in() {
    let e = Engine::new(
        r#"
       import {host,atom,useValue} from '@hermes/plugin-sdk'
       import React from 'react'
       const status=atom('start')
       export default {id:'test',register(c){
         c.onEvent('message.complete',e=>status.set(e.type))
         c.onEvent('*',()=>status.set('private'))
         c.register({area:'statusBar.left',id:'status',render:()=>React.createElement('span',{},useValue(status))})
         c.rest('/own').then(r=>status.set(r.word))
         c.os.writeClipboard('no').catch(()=>{})
         c.os.openExternal('https://example.org').catch(()=>{})
       }}"#,
        r#"{"id":"test"}"#,
    )
    .unwrap();
    let frame = Frame::parse(e.step("{}").unwrap().as_bytes()).unwrap();
    assert_eq!(frame.calls.len(), 1);
    assert_eq!(frame.calls[0].op, "rest");
    assert!(frame.missing.iter().any(|v| v.contains('*')));
    let reply = json!({"kind":"reply","id":frame.calls[0].id,"ok":true,"value":{"word":"returned"}});
    assert!(e.step(&reply.to_string()).unwrap().contains("returned"));
    assert!(e.step(r#"{"kind":"signal","value":"message.complete"}"#).unwrap().contains("message.complete"));
}

#[test]
fn routing_keeps_handlers_and_closes_the_workspace() {
    let e = Engine::new(include_str!("../fixtures/board.js"), r#"{"id":"board"}"#).unwrap();
    let mut tree = Frame::parse(e.step("{}").unwrap().as_bytes()).unwrap().tree.unwrap();
    for (tag, label, next) in [
        ("surface", "Show board", "Fixture board"),
        ("button", "Show details", "Fixture pane"),
        ("button", "Summary", "Workspace content"),
    ] {
        let id = find(&tree, tag, label).unwrap().id;
        let reply = e.step(&json!({"kind":"click","id":id}).to_string()).unwrap();
        assert!(reply.contains(next), "{label}");
        tree = Frame::parse(reply.as_bytes()).unwrap().tree.unwrap();
    }
    let closed = e.step(r#"{"kind":"close","value":"panes"}"#).unwrap();
    assert!(closed.contains("Closed") && !closed.contains("Workspace content"));
}

#[test]
fn theme_data_reaches_the_registry_and_is_removed() {
    let e=Engine::new(r#"
       import React from 'react'
       import {THEMES_AREA} from '@hermes/plugin-sdk'
       export default {id:'test',register(ctx){
         const off=ctx.register({id:'ocean',area:THEMES_AREA,data:{name:'ocean',label:'Ocean',colors:{primary:'#008899'}}})
         ctx.register({id:'remove',area:'statusBar.right',render:()=>React.createElement('button',{onClick:off},'Remove')})
       }}
    "#,r#"{"id":"test"}"#).unwrap();
    let tree = Frame::parse(e.step("{}").unwrap().as_bytes()).unwrap().tree.unwrap();
    assert_eq!(tree.children[0].props["theme"]["name"], "ocean");
    let id = find(&tree, "button", "Remove").unwrap().id;
    assert!(!e.step(&json!({"kind":"click","id":id}).to_string()).unwrap().contains("ocean"));
}

#[test]
fn form_and_sdk_controls_dispatch_to_their_handlers() {
    let engine = Engine::new(
        r#"
      import {Switch,Select,SelectItem} from '@hermes/plugin-sdk'
      import React from 'react'
      const h=React.createElement
      export default {id:'test',register(ctx){
        function View(){
          const [enabled,set]=React.useState(false)
          const [choice,select]=React.useState('first')
          return h('form',{onSubmit:e=>{e.preventDefault();ctx.storage.set('choice',choice)}},
            h(Switch,{checked:enabled,onCheckedChange:set},'Enabled'),
            h(Select,{value:choice,onValueChange:select},h(SelectItem,{value:'second'},'Second')),
            h('button',{type:'submit',disabled:!enabled},'Save'))
        }
        ctx.register({id:'form',area:'settings.plugins',render:View})
      }}
    "#,
        r#"{"id":"test"}"#,
    )
    .unwrap();
    let mut frame = Frame::parse(engine.step("{}").unwrap().as_bytes()).unwrap();
    for (event, tag, label) in [("click", "switch", "Enabled"), ("change", "select", ""), ("click", "button", "Save")] {
        let id = find(frame.tree.as_ref().unwrap(), tag, label).unwrap().id;
        let event = json!({"kind":event,"id":id,"value":"second"});
        frame = Frame::parse(engine.step(&event.to_string()).unwrap().as_bytes()).unwrap();
    }
    assert_eq!(frame.storage.unwrap()["choice"], "second");
}

#[test]
fn composer_calls_are_explicit_and_have_no_read_channel() {
    let engine = Engine::new(include_str!("../fixtures/writer.js"), r#"{"id":"writer"}"#).unwrap();
    let frame = Frame::parse(engine.step("{}").unwrap().as_bytes()).unwrap();
    assert!(frame.calls.is_empty());
    let root = frame.tree.unwrap();
    for (label, verb) in
        [("Draft", "setDraft"), ("Insert", "insertText"), ("Focus", "focus"), ("Request send", "submit")]
    {
        let id = find(&root, "button", label).unwrap().id;
        let next = Frame::parse(engine.step(&json!({"kind":"click","id":id}).to_string()).unwrap().as_bytes()).unwrap();
        assert_eq!(next.calls.len(), 1);
        assert_eq!(next.calls[0].args["verb"], verb);
    }
}

#[test]
fn transcript_renderers_only_mount_on_request() {
    let engine = Engine::new(include_str!("../fixtures/reader.js"), r#"{"id":"reader"}"#).unwrap();
    let tree = |value: Value| Frame::parse(engine.step(&value.to_string()).unwrap().as_bytes()).unwrap().tree.unwrap();
    let root = tree(json!({}));
    assert!(find(&root, "strong", "Note").is_none());
    let empty = tree(json!({"kind":"slot","value":{"area":"chat.empty","ticket":"a","props":{"sessionId":"new"}}}));
    assert!(find(&empty, "strong", "New notebook").is_some());
    let shown = tree(
        json!({"kind":"slot","value":{"area":"transcript.directives","ticket":"b","name":"note","props":{"attrs":{"title":"Example"}}}}),
    );
    assert!(find(&shown, "strong", "New notebook").is_none());
    assert!(find(&shown, "p", "Example").is_some());
    let hidden = tree(json!({"kind":"slot","value":null}));
    assert!(find(&hidden, "p", "Example").is_none());
}

#[test]
fn shape_properties_survive_reconciliation() {
    let engine = Engine::new(include_str!("../fixtures/chart.js"), r#"{"id":"chart"}"#).unwrap();
    let root = Frame::parse(
        engine
            .step(r#"{"kind":"slot","value":{"area":"chat.empty","ticket":"a","props":{"sessionId":"new"}}}"#)
            .unwrap()
            .as_bytes(),
    )
    .unwrap()
    .tree
    .unwrap();
    assert_eq!(find(&root, "path", "M4 43").unwrap().props["strokeWidth"], 3);
    assert!(find(&root, "svg", "0 0 160 56").is_some());
    assert!(find(&root, "img", "data:image/png;base64,").is_some());
}
