//! What a plugin finds around it: errors that stay where they are, timers, a window, Intl.
use super::*;
use std::collections::VecDeque;

fn engine(body: &str) -> Engine {
    let source = format!(
        "import React from 'react'\nimport * as sdk from '@hermes/plugin-sdk'\nconst h=React.createElement\n{body}"
    );
    Engine::new(&source, r#"{"id":"test"}"#).unwrap()
}
fn turn(engine: &Engine, event: Value) -> Frame {
    Frame::parse(engine.step(&event.to_string()).unwrap().as_bytes()).unwrap()
}
/// The value of an expression, seen through a view of the plugin.
fn eval(expression: &str) -> Value {
    let e = engine(&format!(
        "export default {{id:'test',register(ctx){{ctx.register({{id:'a',area:'composer.top',render:()=>h('b',{{}},JSON.stringify({expression}))}})}}}}"
    ));
    let frame = turn(&e, json!({}));
    let tree = frame.tree.unwrap();
    fn text(n: &Node) -> Option<&str> {
        n.props.get("text").and_then(Value::as_str).or_else(|| n.children.iter().find_map(text))
    }
    serde_json::from_str(text(&tree).unwrap_or_else(|| panic!("{expression}: {:?}", frame.errors))).unwrap()
}
fn wait(engine: &Engine, ms: u64) -> Frame {
    std::thread::sleep(Duration::from_millis(ms));
    turn(engine, json!({"kind":"tick"}))
}

#[test]
fn one_broken_part_leaves_the_others_alone() {
    let e = Engine::new(include_str!("../../fixtures/rough.js"), r#"{"id":"rough"}"#).unwrap();
    let first = turn(&e, json!({}));
    let tree = first.tree.unwrap();
    assert!(find(&tree, "fault", "nothing to show").is_some());
    assert!(find(&tree, "span", "still here").is_some());
    assert!(find(&tree, "span", "never").is_none());
    let nav = find(&tree, "surface", "Rough edges").unwrap().id;
    turn(&e, json!({"kind":"click","id":nav,"count":1}));
    let mut late = wait(&e, 90);
    for _ in 0..4 {
        late = wait(&e, 20);
    }
    let tree = late.tree.unwrap();
    assert!(find(&tree, "p", "go on").is_some() && find(&tree, "p", "heard").is_some());
    for text in ["TypeError: a broken timer", "a broken listener", "a broken promise", "a broken condition"] {
        assert!(late.errors.iter().any(|e| e.contains(text)), "{text}: {:?}", late.errors);
    }
    assert!(late.missing.iter().any(|m| m == "ctx.noSuchThing"));
    // A click that throws, and one that breaks the page. The page can be opened again.
    let press =
        |label: &str, tree: &Node| json!({"kind":"click","count":1,"id":find(tree, "Button", label).unwrap().id});
    let frame = turn(&e, press("Break a button", &tree));
    assert!(frame.errors.iter().any(|e| e.contains("a broken button")));
    let broken = turn(&e, press("Break this page", &tree)).tree.unwrap();
    let note = find(&broken, "fault", "broken by a click").unwrap().id;
    assert!(find(&broken, "span", "still here").is_some());
    let again = turn(&e, json!({"kind":"click","id":note,"count":1})).tree.unwrap();
    assert!(find(&again, "Button", "Break this page").is_some());
    assert!(e.step(r#"{"kind":"stop"}"#).is_ok());
}

#[test]
fn a_module_that_cannot_start_says_why() {
    for (source, reason) in [
        ("throw TypeError('no luck')", "TypeError: no luck"),
        ("export default {id:'other',register(){}}", "calls itself other"),
        ("export default {", "SyntaxError"),
    ] {
        let error = Engine::new(source, r#"{"id":"test"}"#).err().unwrap();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn timers_and_listeners_of_the_plugin_end_with_it() {
    let e = engine(
        r#"let n=0
        export default {id:'test',register(ctx){
          const off=ctx.setInterval(()=>{n++},16)
          ctx.setTimeout(off,60)
          const stop=ctx.setTimeout(()=>{throw Error('cancelled')},20)
          stop()
          ctx.addEventListener(document,'x',()=>{throw Error('gone')})()
          document.dispatchEvent(new Event('x'))
          ctx.addEventListener(window,'resize',()=>{throw Error('disposed')})
          ctx.setInterval(()=>{throw Error('disposed')},100000)
        }}"#,
    );
    turn(&e, json!({}));
    let mut last = wait(&e, 70);
    last = if last.errors.is_empty() { wait(&e, 40) } else { last };
    assert_eq!(last.errors, Vec::<String>::new());
    // Only the long one is left.
    assert!(last.next.unwrap() > 90000);
    turn(&e, json!({"kind":"stop"}));
    turn(&e, json!({"kind":"view","value":{"width":300}}));
    let after = wait(&e, 0);
    assert_eq!((after.next, after.errors.len()), (None, 0));
}

#[test]
fn the_window_answers_what_it_knows() {
    for (expression, expected) in [
        (
            "[window===globalThis,document.hidden,document.visibilityState,document.hasFocus()]",
            json!([true, false, "visible", true]),
        ),
        (
            "[document.querySelector('.app'),document.querySelectorAll('nav').length,document.getElementById('root')]",
            json!([null, 0, null]),
        ),
        ("[innerWidth,window.innerHeight,typeof devicePixelRatio]", json!([1024, 768, "number"])),
        (
            "[matchMedia('(max-width: 500px)').matches,matchMedia('(min-width: 900px) and (prefers-color-scheme: light)').matches]",
            json!([false, true]),
        ),
        (
            "[typeof fetch,typeof WebSocket,typeof indexedDB,window.hermesDesktop===undefined]",
            json!(["undefined", "undefined", "undefined", true]),
        ),
        (
            "[navigator.language,navigator.onLine,location.hash,typeof navigator.mediaDevices]",
            json!(["en-US", true, "", "undefined"]),
        ),
        (
            "(()=>{localStorage.setItem('a',1);sessionStorage.setItem('b','2');return [localStorage.getItem('a'),localStorage.length,sessionStorage.getItem('b'),localStorage.getItem('c')]})()",
            json!(["1", 1, "2", null]),
        ),
        (
            "(()=>{const u=new URL('../x?q=1#z','https://example.org/a/b/c');u.searchParams.append('k','한 글');return [u.href,u.host,String(new URLSearchParams({a:'1 2'}))]})()",
            json!(["https://example.org/a/x?q=1&k=%ED%95%9C+%EA%B8%80#z", "example.org", "a=1+2"]),
        ),
        (
            "[atob(btoa('hello')),new TextDecoder().decode(new TextEncoder().encode('한글 é 🙂')),new Blob(['한']).size]",
            json!(["hello", "한글 é 🙂", 3]),
        ),
        ("structuredClone({a:[1,{b:2}],d:new Date(0)})", json!({"a":[1,{"b":2}],"d":"1970-01-01T00:00:00.000Z"})),
        (
            "[crypto.randomUUID()===crypto.randomUUID(),/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(sdk.randomUuid())]",
            json!([false, true]),
        ),
        ("(()=>{const a=crypto.getRandomValues(new Uint32Array(64));return new Set(a).size>60})()", json!(true)),
        (
            "(()=>{const s=document.createElement('style');s.id='mine';s.textContent='.a{color:red}';document.head.appendChild(s);const there=!!document.getElementById('mine');s.remove();return [there,!!document.getElementById('mine')]})()",
            json!([true, false]),
        ),
        (
            "(()=>{const seen=[];new IntersectionObserver(()=>{}).observe(document.body);new MutationObserver(()=>seen.push(1)).observe(document.body);return seen.length})()",
            json!(0),
        ),
    ] {
        assert_eq!(eval(expression), expected, "{expression}");
    }
}

#[test]
fn what_cannot_work_is_named_and_throws_only_in_use() {
    let e = engine(
        r#"export default {id:'test',register(ctx){
          if(!window.fetch) ctx.log=1
          const files=ctx.files, sessions=sdk.host.sessions
          try{files.open()}catch{}
          for(const f of [()=>sessions.list(),()=>document.createElement('canvas').getContext('2d'),()=>addEventListener('keydown',()=>{})]) try{f()}catch{}
          sdk.host.agents().catch(()=>{})
          sdk.host.state.sessionTiles.get()
        }}"#,
    );
    let frame = turn(&e, json!({}));
    for name in
        ["fetch", "ctx.files", "host.sessions", "canvas", "window.keydown", "host.agents", "host.state.sessionTiles"]
    {
        assert!(frame.missing.iter().any(|m| m == name), "{name}: {:?}", frame.missing);
    }
    assert_eq!(frame.errors, Vec::<String>::new());
}

#[test]
fn dates_and_numbers_in_both_languages() {
    // The expected texts are those of ICU, with plain spaces.
    let at = "new Date(2026,11,25,15,4,9)";
    for (expression, english, korean) in [
        (format!("{at}.toLocaleString(LANG)"), "12/25/2026, 3:04:09 PM", "2026. 12. 25. 오후 3:04:09"),
        (format!("{at}.toLocaleTimeString(LANG,{{hour:'2-digit',minute:'2-digit'}})"), "03:04 PM", "오후 03:04"),
        (format!("{at}.toLocaleTimeString(LANG,{{hour:'2-digit',minute:'2-digit',hour12:false}})"), "15:04", "15:04"),
        (format!("{at}.toLocaleDateString(LANG,{{month:'short',day:'numeric'}})"), "Dec 25", "12월 25일"),
        (format!("{at}.toLocaleDateString(LANG,{{weekday:'long'}})"), "Friday", "금요일"),
        (
            format!("Intl.DateTimeFormat(LANG,{{dateStyle:'medium',timeStyle:'short'}}).format({at})"),
            "Dec 25, 2026, 3:04 PM",
            "2026. 12. 25. 오후 3:04",
        ),
        (
            format!("new Intl.DateTimeFormat(LANG,{{dateStyle:'full'}}).format({at})"),
            "Friday, December 25, 2026",
            "2026년 12월 25일 금요일",
        ),
        ("(1234567.891).toLocaleString(LANG)".into(), "1,234,567.891", "1,234,567.891"),
        ("(0.256).toLocaleString(LANG,{style:'percent'})".into(), "26%", "26%"),
        ("(1234.5).toLocaleString(LANG,{style:'currency',currency:'KRW'})".into(), "₩1,235", "₩1,235"),
        ("(12345).toLocaleString(LANG,{notation:'compact'})".into(), "12K", "1.2만"),
        ("new Intl.RelativeTimeFormat(LANG,{numeric:'auto'}).format(-1,'day')".into(), "yesterday", "어제"),
        ("new Intl.RelativeTimeFormat(LANG).format(-5,'minutes')".into(), "5 minutes ago", "5분 전"),
        ("new Intl.ListFormat(LANG).format(['a','b','c'])".into(), "a, b, and c", "a, b 및 c"),
        ("new Intl.PluralRules(LANG).select(1)".into(), "one", "other"),
    ] {
        assert_eq!(eval(&expression.replace("LANG", "'en-US'")), english, "{expression}");
        assert_eq!(eval(&expression.replace("LANG", "'ko'")), korean, "{expression}");
    }
    assert_eq!(
        eval("['b','A','a','item10','item2'].sort((x,y)=>x.localeCompare(y,undefined,{numeric:true}))"),
        json!(["a", "A", "b", "item2", "item10"])
    );
    // A zone that is not known here is an error, never a wrong hour.
    assert_eq!(
        eval(
            "(()=>{try{return new Date().toLocaleString('en',{timeZone:'America/Toronto'})}catch(e){return e.name}})()"
        ),
        "RangeError"
    );
}

#[test]
fn storage_counts_bytes_and_survives_a_full_store() {
    let e = engine(
        r#"export default {id:'test',register(ctx){
          ctx.storage.set('small',{a:1})
          const copy=ctx.storage.get('small')
          copy.a=2
          ctx.storage.set('kept',ctx.storage.get('small').a)
          try{ctx.storage.set('big','한'.repeat(50000))}catch(e){ctx.storage.set('error',e.name)}
          localStorage.setItem('word','x')
        }}"#,
    );
    let values = turn(&e, json!({})).storage.unwrap();
    assert_eq!(
        values,
        json!({"small":{"a":1},"kept":1,"error":"QuotaExceededError","window.localStorage":{"word":"x"}})
    );
}

#[test]
fn measured_elements_hear_of_their_size() {
    let e = engine(
        r#"export default {id:'test',register(ctx){
          function View(){
            const ref=React.useRef(null),[width,set]=React.useState(0)
            React.useEffect(()=>{
              const seen=new ResizeObserver(([entry])=>set(entry.contentRect.width))
              seen.observe(ref.current)
              return ()=>seen.disconnect()
            },[])
            return h('div',{ref},h('p',{},'width '+width))
          }
          ctx.register({id:'a',area:'composer.top',render:View})
        }}"#,
    );
    let tree = turn(&e, json!({})).tree.unwrap();
    let id = find(&tree, "div", "width 0").unwrap();
    assert_eq!(id.props["measure"], true);
    let size = json!({"kind":"size","id":id.id,"value":{"x":0,"y":0,"width":320,"height":20}});
    assert!(find(&turn(&e, size.clone()).tree.unwrap(), "p", "width 320").is_some());
    assert!(turn(&e, size).tree.is_none());
}

#[test]
fn a_view_that_is_too_big_is_cut_and_the_rest_stays() {
    let e = engine(
        r#"let deep=h('b',{},'end')
        for(let i=0;i<80;i++) deep=h('div',{},deep)
        export default {id:'test',register(ctx){
          ctx.register({id:'long',area:'composer.top',render:()=>h('div',{},Array.from({length:5000},(_,i)=>h('p',{key:i,className:'x'+i},'한글 '+i)))})
          ctx.register({id:'deep',area:'composer.top',render:()=>deep})
          ctx.register({id:'small',area:'composer.bottom',render:()=>h('p',{},'small')})
        }}"#,
    );
    let frame = turn(&e, json!({}));
    let tree = frame.tree.unwrap();
    fn count(n: &Node, tag: &str) -> usize {
        (n.tag == tag) as usize + n.children.iter().map(|c| count(c, tag)).sum::<usize>()
    }
    assert_eq!(count(&tree, "cut"), 2);
    assert!(find(&tree, "p", "small").is_some());
    assert!(frame.missing.iter().any(|m| m == "large view"));
}

/// The documentation of the full app tells plugins to ask for these with `typeof` or `?.`. What it promises to be there
/// refuses with the answer that it documents.
#[test]
fn a_plugin_that_asks_first_finds_its_other_way() {
    let e = engine(
        r#"export default {id:'test',register(ctx){
          const absent=[ctx.onRequest,ctx.pet,ctx.preview,ctx.files,sdk.host.retainProfileSocket]
          const refused=[ctx.runAction('view.showBrowser').ok,ctx.listActions().length,typeof ctx.socket('/x',()=>{})]
          ctx.register({id:'a',area:'composer.top',
            render:()=>h('b',{},absent.every(v=>v===undefined)?refused.join():'stub')})
          ctx.onRequest('foo',()=>{})
        }}"#,
    );
    let frame = turn(&e, json!({}));
    assert!(find(frame.tree.as_ref().unwrap(), "b", "false,0,function").is_some(), "{:?}", frame.tree);
    assert!(frame.missing.contains(&"ctx.onRequest".into()));
    assert!(frame.errors.iter().any(|e| e.contains("TypeError")), "a call without asking: {:?}", frame.errors);
}

#[test]
fn a_name_that_is_not_there_can_be_asked_for() {
    let e = engine(
        r#"import {useNothing,NO_AREAS} from '@hermes/plugin-sdk'
        export default {id:'test',register(ctx){
          ctx.pet?.say('hello')
          const seen=[typeof ctx.request,typeof sdk.host.pets,typeof sdk.host.request,typeof useNothing,typeof sdk.useNowhere,'pet' in ctx,NO_AREAS.top===undefined]
          sdk.useNowhere?.()
          ctx.register({id:'a',area:'composer.top',render:()=>h('b',{},JSON.stringify(seen))})
        }}"#,
    );
    let frame = turn(&e, json!({}));
    let seen = r#"["undefined","undefined","function","undefined","undefined",false,false]"#;
    assert!(find(frame.tree.as_ref().unwrap(), "b", seen).is_some(), "{:?}", frame.tree);
    assert_eq!(frame.errors, Vec::<String>::new());
    for name in ["ctx.pet", "ctx.request", "host.pets", "useNothing", "useNowhere"] {
        assert!(frame.missing.iter().any(|m| m == name), "{name}: {:?}", frame.missing);
    }
}

/// Answers every request of the frames until nothing is asked any more.
fn serve(engine: &Engine, first: Frame, mut answer: impl FnMut(&Call) -> Value) -> (Vec<usize>, Frame) {
    let (mut sizes, mut last, mut open) = (Vec::new(), first, VecDeque::new());
    for _ in 0..200 {
        let listed = std::mem::take(&mut last.calls);
        if !listed.is_empty() {
            sizes.push(listed.len());
        }
        open.extend(listed);
        assert!(open.len() <= 4);
        last = match (open.pop_front(), last.next) {
            (Some(call), _) => {
                let mut event = answer(&call);
                (event["kind"], event["id"]) = ("reply".into(), call.id.into());
                turn(engine, event)
            }
            (None, Some(ms)) => wait(engine, ms.min(1200) as u64),
            (None, None) => break,
        };
    }
    (sizes, last)
}

#[test]
fn many_requests_wait_for_their_turn() {
    let e = engine(
        r#"const told=[]
        export default {id:'test',register(ctx){
          for(let i=0;i<14;i++) ctx.rest('/'+i).then(v=>told.push(v),e=>told.push(e.status??e.message))
          sdk.host.request('ping').then(()=>told.push('pong'))
          ctx.register({id:'a',area:'composer.top',render(){
            const [,again]=React.useState(0)
            React.useEffect(()=>{const t=setInterval(()=>again(n=>n+1),50);return ()=>clearInterval(t)},[])
            return h('b',{},JSON.stringify(told))
          }})
        }}"#,
    );
    let mut n = 0;
    let (sizes, _) = serve(&e, turn(&e, json!({})), |call| {
        n += 1;
        match call.args["path"].as_str() {
            Some("/3") => json!({"ok":false,"value":{"status":404,"detail":"no such row"}}),
            Some("/5") => json!({"ok":false,"value":null}),
            _ => json!({"ok":true,"value":1}),
        }
    });
    assert_eq!((n, sizes[0]), (15, 4));
    let frame = wait(&e, 60);
    // The status reaches the plugin. Only the closed door is on the row.
    assert_eq!(frame.missing, ["rest"]);
    let tree = turn(&e, json!({"kind":"view","value":{"width":300}})).tree.unwrap();
    let text = r#"[1,1,1,404,1,"rest is not available in this app",1,1,1,1,1,1,1,1,"pong"]"#;
    assert!(find(&tree, "b", text).is_some(), "{tree:?}");
}

#[test]
fn a_query_asks_again_by_itself() {
    let e = engine(
        r#"let n=0
        const Count=()=>h('b',{},'asked '+(sdk.useQuery({queryKey:['a'],queryFn:async()=>++n,refetchInterval:20}).data??0))
        export default {id:'test',register(ctx){ctx.register({id:'a',area:'composer.top',render:()=>h(Count)})}}"#,
    );
    let mut last = turn(&e, json!({})).tree;
    for _ in 0..12 {
        last = wait(&e, 20).tree.or(last);
    }
    assert!(asked(last.as_ref().unwrap()) >= 3, "{last:?}");
}
fn asked(tree: &Node) -> u32 {
    let text =
        |n: &Node| n.props.get("text").and_then(Value::as_str).and_then(|t| t.strip_prefix("asked ")?.parse().ok());
    text(tree).or_else(|| tree.children.iter().map(asked).max()).unwrap_or_default()
}

#[test]
fn what_plugins_draw_with_needs_nothing_that_is_missing() {
    for (id, name, source) in [
        ("gallery", "Gallery", include_str!("../../fixtures/gallery.js")),
        ("planner", "Planner", include_str!("../../fixtures/planner.js")),
    ] {
        let e = Engine::new(source, &json!({ "id": id }).to_string()).unwrap();
        let tree = turn(&e, json!({})).tree.unwrap();
        let nav = tree.children.iter().find(|n| n.props["area"] == "sidebar.nav" && n.props["title"] == name).unwrap();
        let page = turn(&e, json!({"kind":"click","id":nav.id,"count":1}));
        assert!(page.tree.is_some_and(|tree| tree.children.iter().any(|n| !n.children.is_empty())));
        assert!(page.missing.is_empty() && page.errors.is_empty(), "{id}: {:?} {:?}", page.missing, page.errors);
    }
}

#[test]
fn half_an_emoji_does_not_end_the_plugin() {
    let e = Engine::new(
        r#"import {createElement as h} from 'react'
        export default {id:'x',register(c){
            c.storage.set('cut','ab😀'.slice(0,3)); c.storage.set('😀'.slice(1),1)
            c.register({id:'a',area:'statusBar.left',title:'t😀'.slice(0,2),render:()=>h('p',{title:'\\ud83d \\'},'안녕 😀'.slice(0,4),h('b',{},'whole 😀'))})
        }}"#,
        r#"{"id":"x"}"#,
    )
    .unwrap();
    let frame = turn(&e, json!({}));
    assert_eq!(frame.storage.unwrap(), json!({"cut": "ab\u{fffd}", "\u{fffd}": 1}));
    let tree = frame.tree.unwrap();
    assert!(
        find(&tree, "p", "안녕 \u{fffd}").is_some() && find(&tree, "b", "whole 😀").is_some(),
        "{:?}",
        frame.errors
    );
    let paragraph = find(&tree, "p", "안녕 \u{fffd}").unwrap();
    assert_eq!(paragraph.props["title"], "\\ud83d \\", "a backslash of the text stays one");
}

#[test]
fn a_status_entry_is_a_button_a_menu_or_a_card() {
    let e = Engine::new(
        r#"import {createElement as h} from 'react'; import {host} from '@hermes/plugin-sdk'
        const say=message=>()=>host.notify(message)
        export default {id:'x',register(c){ c.registerMany([
            {id:'a',area:'statusBar.left',data:{label:'Plain',onSelect:say('plain')}},
            {id:'b',area:'statusBar.right',data:{label:'Menu',menuItems:[{id:'1',label:'One',onSelect:say('one')},{id:'2',label:'Two',hidden:true}]}},
            {id:'d',area:'statusBar.right',data:{label:'Card',menuContent:close=>h('button',{onClick:close},'Done')}},
            {id:'e',area:'statusBar.right',data:{label:'Only text'}}])}}"#,
        r#"{"id":"x"}"#,
    )
    .unwrap();
    let click = |tag: &str, label: &str, tree: &Node| {
        let id = find(tree, tag, label).unwrap_or_else(|| panic!("{label}")).id;
        turn(&e, json!({"kind":"click","id":id,"count":1}))
    };
    let tree = turn(&e, json!({})).tree.unwrap();
    assert_eq!(find(&tree, "Button", "Only text").unwrap().props["disabled"], true);
    assert_eq!(click("Button", "Plain", &tree).calls[0].args["text"], "plain");
    let open = click("Button", "Menu", &tree).tree.unwrap();
    assert!(find(&open, "popover", "One").is_some() && find(&open, "popover", "Two").is_none());
    let chosen = click("button", "One", &open);
    assert_eq!(chosen.calls[0].args["text"], "one");
    let card = click("Button", "Card", &chosen.tree.unwrap()).tree.unwrap();
    assert!(find(&card, "popover", "Done").is_some());
    assert!(find(&click("button", "Done", &card).tree.unwrap(), "popover", "Done").is_none());
}

#[test]
fn what_a_plugin_holds_is_measured_before_it_asks() {
    let e = Engine::new(
        r#"import {createElement as h,useRef,useState} from 'react'; import {Button} from '@hermes/plugin-sdk'
        function Bar(){ const at=useRef(null),[wide,set]=useState('unknown')
            return h('div',{},h(Button,{ref:at,onClick:()=>set('wide '+at.current.getBoundingClientRect().width)},'Ask'),h('p',{},String(wide))) }
        export default {id:'x',register(c){c.register({id:'a',area:'statusBar.left',render:()=>h(Bar)})}}"#,
        r#"{"id":"x"}"#,
    )
    .unwrap();
    let tree = turn(&e, json!({})).tree.unwrap();
    let button = find(&tree, "Button", "Ask").unwrap();
    assert_eq!(button.props["measure"], "size");
    turn(&e, json!({"kind":"size","id":button.id,"value":{"x":4,"y":5,"width":90,"height":24}}));
    let after = turn(&e, json!({"kind":"click","id":button.id,"count":1})).tree.unwrap();
    assert!(find(&after, "p", "wide 90").is_some(), "{after:?}");
    assert_eq!(find(&after, "Button", "Ask").unwrap().props["measure"], true, "now its place counts too");
}

#[test]
fn channels_reach_the_plugin_itself() {
    let e = Engine::new(
        r#"import {createElement as h} from 'react'; import {atom,useValue} from '@hermes/plugin-sdk'
        const heard=atom('nothing'),[a,b,c]=['x','x','y'].map(name=>new BroadcastChannel(name))
        a.onmessage=()=>heard.set('echo'); c.onmessage=()=>heard.set('other name'); b.addEventListener('message',e=>heard.set('got '+e.data.n))
        a.postMessage({n:1})
        const Row=()=>h('p',{},useValue(heard))
        export default {id:'x',register(c){c.register({id:'a',area:'statusBar.left',render:()=>h(Row)})}}"#,
        r#"{"id":"x"}"#,
    )
    .unwrap();
    let (first, after) = (turn(&e, json!({})), wait(&e, 10));
    let tree = after.tree.or(first.tree).unwrap();
    assert!(find(&tree, "p", "got 1").is_some(), "{tree:?} {:?}", after.errors);
    assert!(after.missing.is_empty());
}

#[test]
fn sound_is_refused_and_not_pretended() {
    let e = engine(
        r#"export default {id:'test',register(){
          const a=new Audio('x.mp3')
          a.volume=0.5; a.addEventListener('playing',()=>{throw Error('it plays')})
          if(!(a instanceof Element)||a.canPlayType('audio/mpeg')) throw Error('not an element')
          a.play().catch(e=>{throw Error('refused: '+e.message)})
        }}"#,
    );
    turn(&e, json!({}));
    let frame = wait(&e, 5);
    assert_eq!(frame.missing, ["audio"]);
    assert!(frame.errors.iter().all(|e| e.contains("refused: audio is not available")), "{:?}", frame.errors);
    assert_eq!(frame.errors.len(), 1);
}

#[test]
fn a_plugin_can_ask_to_scroll() {
    let e = Engine::new(
        r#"import {createElement as h,useEffect,useRef} from 'react'
        function Log(){ const at=useRef(null),row=useRef(null)
            useEffect(()=>{at.current.scrollTop=at.current.scrollHeight},[])
            return h('div',{},h('pre',{ref:at,className:'overflow-y-auto'},'log'),h('p',{ref:row},'row'),
                h('button',{onClick:()=>{row.current.scrollIntoView({block:'nearest'});at.current.scrollTo({top:0})}},'Up')) }
        export default {id:'x',register(c){c.register({id:'a',area:'statusBar.left',render:()=>h(Log)})}}"#,
        r#"{"id":"x"}"#,
    )
    .unwrap();
    let first = turn(&e, json!({}));
    let tree = wait(&e, 40).tree.or(first.tree).unwrap();
    let wish = &find(&tree, "pre", "log").unwrap().props["scroll"];
    assert_eq!(wish["to"], "end");
    assert!(find(&tree, "p", "row").unwrap().props.get("reveal").is_none());
    let id = find(&tree, "button", "Up").unwrap().id;
    let after = turn(&e, json!({"kind":"click","id":id,"count":1}));
    let tree = after.tree.unwrap();
    assert_eq!(find(&tree, "pre", "log").unwrap().props["scroll"]["to"], 0);
    assert!(find(&tree, "p", "row").unwrap().props["reveal"].is_u64());
    assert!(after.missing.is_empty());
}
