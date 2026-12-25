//! Components and doors of the SDK, the travel of events and the plugin's own style sheets.
use super::*;

struct Page {
    engine: Engine,
    frame: Frame,
    tree: Node,
    looks: Vec<Look>,
}
impl Page {
    /// `body` is the content of a view, `setup` runs in `register`.
    fn new(setup: &str, body: &str) -> Self {
        let source = format!(
            "import React from 'react'\nimport * as sdk from '@hermes/plugin-sdk'\nconst h=React.createElement\n
             export default {{id:'test',register(ctx){{{setup}
               function View(){{{body}}}
               ctx.register({{id:'view',area:'composer.top',render:View}})
             }}}}"
        );
        let config = json!({"id":"test","view":{"words":{"cancel":"Cancel","copy":"Copy"},"themes":[{"name":"ember"}]},"state":{"profile":"default","connectionId":"c1","busy":true}});
        let engine = Engine::new(&source, &config.to_string()).unwrap();
        let node = Node { id: 0, tag: String::new(), look: None, children: vec![], props: Default::default() };
        let mut page = Self { engine, frame: Frame::default(), tree: node, looks: vec![] };
        page.turn(json!({}));
        page
    }
    fn turn(&mut self, event: Value) -> &mut Self {
        self.frame = Frame::parse(self.engine.step(&event.to_string()).unwrap().as_bytes()).unwrap();
        if let Some(tree) = self.frame.tree.take() {
            self.tree = tree;
            self.looks = std::mem::take(&mut self.frame.looks);
        }
        self
    }
    fn at(&self, tag: &str, text: &str) -> &Node {
        find(&self.tree, tag, text)
            .unwrap_or_else(|| panic!("no {tag} {text}: {:?} {:?}", self.frame.errors, self.tree))
    }
    fn has(&self, tag: &str, text: &str) -> bool {
        find(&self.tree, tag, text).is_some()
    }
    fn click(&mut self, tag: &str, text: &str) -> &mut Self {
        let id = self.at(tag, text).id;
        self.turn(json!({"kind":"click","id":id,"count":1}))
    }
    fn style(&self, tag: &str, text: &str) -> Value {
        json!(self.looks[self.at(tag, text).look.unwrap()].style)
    }
}

#[test]
fn a_click_stops_where_the_plugin_stops_it() {
    let mut page = Page::new(
        "const log=sdk.atom('')\nconst add=w=>log.set(log.get()+w)",
        "return h('div',{onClick:()=>add('card ')},h('p',{},'log '+sdk.useValue(log)),
           h('button',{onPointerDown:()=>add('down '),onClick:e=>{e.stopPropagation();add('inner ')}},'Inner'),
           h('span',{onClick:e=>add(e.target.tagName+' ')},'Outer'))",
    );
    page.click("button", "Inner").click("span", "Outer");
    assert!(page.has("p", "log down inner SPAN card "), "{:?}", page.tree);
}

#[test]
fn fields_forms_and_keys_work_as_in_a_browser() {
    let mut page = Page::new(
        "",
        "const [items,set]=React.useState([]),[text,write]=React.useState(''),plain=React.useRef(null)
         return h('form',{onSubmit:e=>{e.preventDefault();set([...items,text+'/'+plain.current.value]);write('')}},
           h('input',{value:text,placeholder:'held',onChange:e=>write(e.target.value.toUpperCase())}),
           h('input',{ref:plain,placeholder:'free',defaultValue:'start'}),
           h('textarea',{placeholder:'area',onKeyDown:e=>{if(e.key==='Enter'&&!e.shiftKey){e.preventDefault();set([...items,'sent'])}}}),
           h('p',{},items.join(',')))",
    );
    let held = page.at("input", "held").id;
    page.turn(json!({"kind":"change","id":held,"value":"abc","seq":4}));
    let field = page.at("input", "held");
    assert_eq!(
        (&field.props["value"], &field.props["seq"], &field.props["held"]),
        (&json!("ABC"), &json!(4), &json!(true))
    );
    let free = page.at("input", "free");
    assert_eq!((&free.props["value"], &free.props["held"]), (&json!("start"), &json!(false)));
    let free = free.id;
    page.turn(json!({"kind":"change","id":free,"value":"typed","seq":1}));
    page.turn(json!({"kind":"key","id":free,"value":{"key":"Enter","shiftKey":false}}));
    assert!(page.has("p", "ABC/typed"));
    assert_eq!(page.at("input", "held").props["value"], "");
    // The plugin takes Enter, and leaves Shift+Enter to the field.
    let area = page.at("textarea", "area").id;
    page.turn(json!({"kind":"key","id":area,"value":{"key":"Enter","shiftKey":false}}));
    assert!(page.frame.defaults.is_empty() && page.has("p", "sent"));
    page.turn(json!({"kind":"key","id":area,"value":{"key":"Enter","shiftKey":true}}));
    assert_eq!(page.frame.defaults, [area]);
}

#[test]
fn native_choices_and_disclosures_keep_their_state() {
    let mut page = Page::new(
        "",
        "const [v,set]=React.useState('b')
         return h('div',{},h('select',{value:v,onChange:e=>set(e.target.value)},h('optgroup',{},h('option',{value:'a'},'First'),h('option',{value:'b'},'Second'))),
           h('p',{},'chose '+v),h('details',{},h('summary',{},'More'),h('em',{},'inside')),
           h('label',{},h('input',{type:'checkbox',onChange:e=>set(String(e.target.checked))}),'Tick'))",
    );
    let options = page.at("select", "").props["options"].clone();
    assert_eq!(options[1], json!({"value":"b","label":"Second","disabled":false}));
    let id = page.at("select", "").id;
    page.turn(json!({"kind":"change","id":id,"value":"a"}));
    assert!(page.has("p", "chose a") && !page.has("em", "inside"));
    page.click("summary", "More");
    assert!(page.has("em", "inside"));
    page.click("label", "Tick");
    assert!(page.has("p", "chose true"));
    assert_eq!(page.at("input", "checkbox").props["selected"], true);
}

#[test]
fn popups_open_close_and_confirm() {
    let mut page = Page::new(
        "const log=sdk.atom('none')",
        "const [ask,setAsk]=React.useState(false)
         return h('div',{},h('p',{},sdk.useValue(log)),
           h(sdk.DropdownMenu,{},h(sdk.DropdownMenuTrigger,{asChild:true},h(sdk.Button,{},'Menu')),h(sdk.DropdownMenuContent,{},h(sdk.DropdownMenuItem,{onSelect:()=>setAsk(true)},'Delete'))),
           h(sdk.ConfirmDialog,{open:ask,onClose:()=>setAsk(false),title:'Really?',confirmLabel:'Yes',destructive:true,onConfirm:async()=>{if(log.get()==='none'){log.set('failed');throw Error('try again')}log.set('done')}}))",
    );
    assert!(!page.has("popover", ""));
    page.click("Button", "Menu");
    assert_eq!(page.at("popover", "Delete").props["kind"], "menu");
    let menu = page.at("popover", "Delete").id;
    page.turn(json!({"kind":"leave","id":menu}));
    assert!(!page.has("popover", ""));
    page.click("Button", "Menu").click("button", "Delete");
    assert_eq!(page.at("popover", "Really?").props["kind"], "dialog");
    page.click("Button", "Yes");
    assert!(page.has("p", "try again"));
    page.click("Button", "Yes");
    assert!(!page.has("popover", "") && page.has("p", "done"));
}

#[test]
fn an_overdue_timer_cannot_spend_a_click() {
    let mut page = Page::new(
        "let now=Date.now(); Date.now=()=>now
         ctx.setTimeout(()=>{ctx.storage.set('ran',true);ctx.os.writeClipboard('late')},100)",
        "return h('button',{onClick:()=>{now+=100}},'Next')",
    );
    page.click("button", "Next");
    assert!(page.frame.calls.is_empty() && page.frame.storage.is_none());
    assert_eq!(page.frame.next, Some(0));
    page.turn(json!({"kind":"tick"}));
    assert_eq!(page.frame.storage.as_ref().unwrap()["ran"], true);
    assert!(page.frame.calls.is_empty());
    assert!(page.frame.missing.contains(&"writeClipboard without a click".into()));
}

#[test]
fn doors_that_need_a_click_ask_only_in_its_turn() {
    let mut page = Page::new(
        "sdk.host.openSession('early').catch(()=>{})",
        "const act=(name,run)=>h('button',{onClick:run},name)
         return h('div',{},act('Open',async()=>{await null;sdk.host.openSession('s1',{profile:'default'})}),act('New',()=>sdk.host.newChat()),
           act('Theme',()=>sdk.requestTheme('ember')||sdk.requestTheme('unknown')),act('List',()=>sdk.host.listPersistedSessions(null,{profile:'default',limit:20})),
           h('p',{},[sdk.host.activeConnectionId(),sdk.host.state.busy.get(),sdk.host.state.profile.get()].join(' ')))",
    );
    assert!(page.frame.calls.is_empty());
    assert!(page.frame.missing.contains(&"openSession without a click".into()));
    assert!(page.has("p", "c1 true default"));
    for (label, op, args) in [
        ("Open", "openSession", json!({"id":"s1","profile":"default"})),
        ("New", "newChat", json!({"profile":null})),
        ("Theme", "theme", json!({"name":"ember"})),
        ("List", "sessions", json!({"profile":"default","limit":20})),
    ] {
        page.click("button", label);
        assert_eq!(page.frame.calls.len(), 1, "{label}");
        assert_eq!((page.frame.calls[0].op.as_str(), &page.frame.calls[0].args), (op, &args));
    }
}

#[test]
fn an_answer_of_the_own_backend_is_no_closed_door() {
    let mut page = Page::new(
        "",
        "const [text,set]=React.useState('')
         return h('div',{},h('button',{onClick:()=>ctx.rest('/a').catch(e=>set(e.message+' '+e.status))},'Ask'),h('p',{},text))",
    );
    page.click("button", "Ask");
    let id = page.frame.calls[0].id;
    page.turn(json!({"kind":"reply","id":id,"ok":false,"value":{"status":409,"detail":"busy now"}}));
    assert!(page.has("p", "409: busy now 409") && page.frame.missing.is_empty());
    page.click("button", "Ask");
    let id = page.frame.calls[0].id;
    page.turn(json!({"kind":"reply","id":id,"ok":false,"value":null}));
    assert_eq!(page.frame.missing, ["rest"]);
}

#[test]
fn helpers_of_the_sdk_match_the_desktop_app() {
    for (expression, expected) in [
        ("sdk.relativeTime(1000,61000)", "\"1 min. ago\""),
        ("sdk.relativeTime(90000000,0)", "\"tomorrow\""),
        (
            "[sdk.compactNumber(999.4),sdk.compactNumber(1234),sdk.compactNumber(999950),sdk.compactNumber(null)]",
            r#"["999","1.2k","1M","0"]"#,
        ),
        ("sdk.coarseElapsed(7300000)", r#"{"unit":"hour","value":2}"#),
        (
            "[sdk.profileColor('default'),sdk.profileColor('work'),sdk.profileColorSoft('red')]",
            r#"[null,"hsl(1 68% 58%)","color-mix(in srgb, red 16%, transparent)"]"#,
        ),
        (
            "[sdk.PROFILE_SWATCHES.length,sdk.isSubmitEnter({key:'Enter',isComposing:true}),sdk.cn('a',['b',false],{c:1,d:0})]",
            r#"[12,false,"a b c"]"#,
        ),
        (
            "[sdk.SESSION_ROW_AREAS.leading,sdk.COMPOSER_AREAS.middleware,sdk.gatewayActivationEpoch()]",
            r#"["sessionRow.leading","composer.middleware",1]"#,
        ),
        ("String(sdk.useI18n().t.common.cancel)+sdk.useI18n().t.sidebar.row", r#""Cancelrow""#),
    ] {
        let page = Page::new("", &format!("return h('p',{{}},JSON.stringify({expression}))"));
        assert_eq!(page.at("p", "").children[0].props["text"], expected, "{expression}");
    }
}

#[test]
fn every_component_draws_something() {
    let page = Page::new(
        "",
        "const plain=['ErrorState','EmptyState','Skeleton','Loader','GlyphSpinner','Checkbox','Kbd','Badge','StatusDot','DisclosureCaret','Separator','Switch','Input','Textarea',
           'PanelHeader','PanelBody','PanelDetail','PanelEmpty','PanelSectionLabel','PanelBlock','PanelPill','PanelAction','ListRow','SearchField','ScrollArea','MessageTextContent']
         return h('div',{},plain.map(k=>h(sdk[k],{key:k,title:'title '+k,label:'label',onChange(){},'data-k':k},k==='Input'||k==='Checkbox'?undefined:'text '+k)),
           h(sdk.CopyButton,{text:'x'}),h(sdk.KbdGroup,{keys:['Ctrl','K']}),h(sdk.ColorSwatches,{swatches:sdk.PROFILE_SWATCHES,value:null,onChange(){},clearLabel:'Clear'}),
           h(sdk.PanelList,{},h(sdk.PanelListRow,{title:'row',active:true,onSelect(){},menuItems:[{label:'x',onSelect(){}}]})),h(sdk.PanelMeta,{rows:[{label:'a',value:'b'}]}),
           h(sdk.Tip,{label:'hint'},h('i',{},'tipped')),h(sdk.icons.RefreshCw,{size:14}),h(sdk.SandboxedFrame,{}))",
    );
    assert_eq!(page.frame.errors, Vec::<String>::new());
    assert_eq!(page.frame.missing, ["SandboxedFrame"]);
    assert!(!page.has("fault", ""));
    assert_eq!(page.at("i", "tipped").props["title"], "hint");
    assert_eq!(page.at("icon", "RefreshCw").props["name"], "RefreshCw");
    assert_eq!(page.at("Button", "Copy").props["label"], "Copy");
}

#[test]
fn sheets_match_only_what_their_selectors_say() {
    let mut page = Page::new(
        r#"const sheet=document.createElement('style')
        sheet.textContent=`
          /* a { comment } */
          :root{--gap:7px;--ring:var(--ui-accent)}
          .dark .t-word{color:red}
          .t-card{padding:8px 12px;padding-top:2px;color:var(--ui-text-secondary);border-color:var(--ring, blue)}
          .t-card.is-on > .t-word:not(.quiet){font-weight:600;gap:var(--gap)}
          .t-card:hover{background:var(--missing, #123456)}
          .t-card:hover .t-word,.t-card::before{color:green}
          .t-row:first-child,.t-row:nth-child(2n+3){opacity:.5}
          [data-tone="bad"]{color:#f00 !important}
          @media (max-width:600px){.t-card{padding:1px}}
          @media (min-width:601px){.t-word{font-size:20px}}
          @keyframes x{from{opacity:0}to{opacity:1}}
          .t-list{ .t-row{ margin:3px } &.wide{ width:50% } }
          .t-loop{--a:var(--b);--b:var(--a);width:var(--a);height:4px}`
        document.head.append(sheet)"#,
        r#"return h('section',{className:'t-list wide'},
          h('div',{className:'t-card is-on',style:{paddingLeft:3,'--gap':'9px'}},h('b',{className:'t-word'},'one'),h('b',{className:'t-word quiet'},'two')),
          h('div',{className:'t-row','data-tone':'bad'},'second'),h('div',{className:'t-row'},'third'),h('i',{className:'t-loop'},'loop'))"#,
    );
    assert_eq!(
        page.style("div", "one"),
        json!({"padding":"8px 12px","paddingTop":"2px","paddingLeft":3,"color":"var(--ui-text-secondary)","borderColor":"var(--ui-accent)"})
    );
    let look = &page.looks[page.at("div", "one").look.unwrap()];
    assert_eq!(json!(look.hover), json!({"background":"var(--missing,#123456)"}));
    assert_eq!(page.style("b", "one"), json!({"fontWeight":"600","gap":"9px","fontSize":"20px"}));
    assert_eq!(page.style("b", "two"), json!({"fontSize":"20px"}));
    assert_eq!(page.style("div", "second"), json!({"margin":"3px","color":"#f00"}));
    assert_eq!(page.style("div", "third"), json!({"margin":"3px","opacity":".5"}));
    assert_eq!(page.style("section", "one"), json!({"width":"50%"}));
    assert_eq!(page.style("i", "loop"), json!({"height":"4px"}));
    page.turn(json!({"kind":"view","value":{"width":500,"dark":true}}));
    assert_eq!(page.style("div", "one")["padding"], "1px");
    assert_eq!(page.style("b", "two"), json!({"color":"red"}));
}
