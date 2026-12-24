//! A worker has one module, one React tree and one pipe in each direction.
//! The owner of the pipes decides what the plugin can do.
mod process;
pub use process::{Worker, inspect};
use rquickjs::{
    Context, Ctx, Function, Module, Object, Runtime,
    loader::{BuiltinLoader, ImportAttributes, Resolver},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    io::{self, Read, Write},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const ARG: &str = "--desktop-plugin-worker";
pub const MAX_SOURCE: usize = 16 << 20;
const LIMIT: usize = 1 << 20;
const BUNDLE: &str = include_str!("../js/bundle.js");

pub fn hash(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

/// Something for the plugin. `value` of the ones about an element is small and typed by the window.
#[derive(Serialize, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    Tick,
    Signal {
        value: String,
    },
    Slot {
        value: Value,
    },
    Close {
        value: String,
    },
    Reply {
        id: u32,
        ok: bool,
        value: Value,
    },
    /// Size, colours, language and words of the window.
    View {
        value: Value,
    },
    /// What `host.state` shows.
    State {
        value: Value,
    },
    Click {
        id: u32,
        count: usize,
    },
    /// A command or a key binding. It carries no gesture.
    Activate {
        id: u32,
    },
    /// The user has left a popup.
    Leave {
        id: u32,
    },
    /// `seq` counts the edits of a field, so an old answer never overwrites newer text.
    Change {
        id: u32,
        value: Value,
        seq: u32,
    },
    /// A choice in a list or a box.
    Pick {
        id: u32,
        value: Value,
    },
    Key {
        id: u32,
        value: Key,
    },
    Focus {
        id: u32,
        value: bool,
    },
    Hover {
        id: u32,
        value: bool,
    },
    Menu {
        id: u32,
    },
    Size {
        id: u32,
        value: Size,
    },
    Stop,
}

/// What a frame answers, for what the plugin may do with it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Cause {
    /// Time, an answer, the pointer, the window, or letters in a field: no decision of the user.
    #[default]
    Nothing,
    /// A key in a field, where the plugin has the keyboard anyway.
    Key,
    /// A right click, which asks for a menu and nothing else.
    Menu,
    /// A click, a command, a choice, or Enter in a field. Only this opens something over the window.
    Choice,
}

impl Event {
    pub fn cause(&self) -> Cause {
        match self {
            Event::Click { .. } | Event::Activate { .. } | Event::Pick { .. } => Cause::Choice,
            Event::Key { value, .. } if value.key == "Enter" => Cause::Choice,
            Event::Key { .. } => Cause::Key,
            Event::Menu { .. } => Cause::Menu,
            _ => Cause::Nothing,
        }
    }
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Key {
    pub key: &'static str,
    pub shift_key: bool,
    pub ctrl_key: bool,
    pub alt_key: bool,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Deserialize)]
pub struct Declaration {
    pub id: Option<String>,
    pub enabled: bool,
    pub capabilities: Option<Vec<String>>,
    /// Too long to be read before it runs.
    #[serde(default)]
    pub large: bool,
}

#[derive(Debug, Deserialize)]
pub struct Call {
    pub id: u32,
    pub op: String,
    pub args: Value,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Frame {
    pub tree: Option<Node>,
    /// What `Node::look` counts into. Elements of a list share theirs.
    pub looks: Vec<Look>,
    pub storage: Option<Value>,
    pub declaration: Option<Declaration>,
    pub missing: Vec<String>,
    /// What went wrong inside the plugin, for its row.
    pub errors: Vec<String>,
    /// Text areas whose Enter the plugin left alone.
    pub defaults: Vec<u32>,
    pub calls: Vec<Call>,
    pub listens: Vec<String>,
    #[serde(skip)]
    pub click: Option<Instant>,
    #[serde(skip)]
    pub cause: Cause,
    next: Option<u32>,
}

/// The classes of an element and what its style sheets and inline styles come to. Not yet understood.
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Look {
    pub class: String,
    pub style: serde_json::Map<String, Value>,
    pub hover: serde_json::Map<String, Value>,
}

#[derive(Debug, Deserialize)]
pub struct Node {
    pub id: u32,
    pub tag: String,
    pub look: Option<usize>,
    #[serde(default)]
    pub children: Vec<Node>,
    #[serde(flatten)]
    pub props: serde_json::Map<String, Value>,
}
impl Node {
    fn valid(&self, seen: &mut HashSet<u32>, depth: usize) -> bool {
        depth <= 48
            && self.tag.len() <= 80
            && seen.len() < 4096
            && seen.insert(self.id)
            && self.children.iter().all(|c| c.valid(seen, depth + 1))
    }
}
impl Frame {
    fn parse(data: &[u8]) -> io::Result<Self> {
        let result: Self = serde_json::from_slice(data)?;
        if result.tree.as_ref().is_some_and(|n| !n.valid(&mut HashSet::new(), 0))
            || result.calls.len() > 16
            || result.calls.iter().any(|call| call.op.len() > 96)
            || result.listens.len() > 16
            || result.missing.len() > 64
            || result.errors.len() > 8
            || result.defaults.len() > 64
            || result.looks.len() > 4096
            || result.missing.iter().any(|v| v.len() > 256)
            || result.errors.iter().any(|v| v.len() > 1024)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(result)
    }
}

fn read(reader: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut header = [0; 4];
    reader.read_exact(&mut header)?;
    let n = u32::from_le_bytes(header) as usize;
    if !(1..=limit).contains(&n) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut buf = vec![0; n];
    reader.read_exact(&mut buf)?;
    Ok(buf)
}
fn write(writer: &mut impl Write, data: &[u8], limit: usize) -> io::Result<()> {
    if !(1..=limit).contains(&data.len()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    writer.write_all(&(data.len() as u32).to_le_bytes())?;
    writer.write_all(data)?;
    writer.flush()
}

const MODULES: [&str; 5] =
    ["@hermes/plugin-sdk", "@hermes/plugin-sdk/status", "react", "react/jsx-runtime", "react/jsx-dev-runtime"];
struct Exact;
impl Resolver for Exact {
    fn resolve<'js>(
        &mut self,
        _: &Ctx<'js>,
        base: &str,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        if MODULES.contains(&name) { Ok(name.to_owned()) } else { Err(rquickjs::Error::new_resolving(base, name)) }
    }
}

struct Engine {
    ctx: Context,
    deadline: Arc<Mutex<Instant>>,
}

/// What went wrong, in the words of the plugin's own error.
fn failure(cx: &Ctx, error: rquickjs::Error) -> String {
    if !matches!(error, rquickjs::Error::Exception) {
        return error.to_string();
    }
    let thrown = cx.catch();
    let text = match thrown.as_exception() {
        Some(e) => {
            let name = e.get::<_, String>("name").unwrap_or_else(|_| "Error".into());
            format!("{name}: {}", e.message().unwrap_or_default())
        }
        None => thrown.get::<rquickjs::Coerced<String>>().map(|s| s.0).unwrap_or_else(|_| "Error".into()),
    };
    text.chars().take(200).collect()
}

type Outcome<T> = Result<T, String>;

impl Engine {
    fn fresh(start: Duration) -> rquickjs::Result<Self> {
        let rt = Runtime::new()?;
        rt.set_memory_limit(64 << 20);
        rt.set_max_stack_size(768 << 10);
        let deadline = Arc::new(Mutex::new(Instant::now() + start));
        let clock = deadline.clone();
        rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > *clock.lock().unwrap())));
        rt.set_host_promise_rejection_tracker(Some(Box::new(|cx, promise, reason, handled| {
            let _ = host(&cx, "rejected").and_then(|f| f.call::<_, ()>((promise, reason, handled)));
        })));
        let ctx = Context::full(&rt)?;
        ctx.with(|cx| {
            // Random numbers of the system and one digest. The bundle takes both and removes the names.
            let random = Function::new(cx.clone(), |n: usize| {
                let mut bytes = vec![0; n.min(4096)];
                getrandom::fill(&mut bytes).map(|_| bytes).map_err(|_| rquickjs::Error::Unknown)
            })?;
            cx.globals().set("hostRandom", random)?;
            let digest = Function::new(cx.clone(), |bytes: Vec<u8>| Sha256::digest(bytes).to_vec())?;
            cx.globals().set("hostDigest", digest)?;
            cx.eval::<(), _>(BUNDLE)
        })?;
        Ok(Self { ctx, deadline })
    }

    fn inspect(source: &str) -> rquickjs::Result<String> {
        Self::fresh(process::READ)?.ctx.with(|cx| host(&cx, "inspect")?.call((source,)))
    }

    fn new(source: &str, config: &str) -> Outcome<Self> {
        let engine = Self::fresh(process::START).map_err(|e| e.to_string())?;
        let ctx = &engine.ctx;
        let loader = ctx.with(|cx| {
            let load = || {
                host(&cx, "prepare")?.call::<_, ()>((source,))?;
                let shim = host(&cx, "shim")?;
                let mut loader = BuiltinLoader::default();
                for name in MODULES {
                    loader.add_module(name, shim.call::<_, String>((name,))?);
                }
                Ok(loader)
            };
            load().map_err(|e| failure(&cx, e))
        })?;
        ctx.runtime().set_loader(Exact, loader);
        ctx.with(|cx| {
            let load = || {
                let (module, promise) = Module::declare(cx.clone(), "plugin.js", source)?.eval()?;
                promise.finish::<()>()?;
                let plugin: Object = module.get("default")?;
                host(&cx, "start")?.call::<_, ()>((plugin, config))
            };
            load().map_err(|e| failure(&cx, e))
        })?;
        Ok(engine)
    }

    fn step(&self, event: &str) -> Outcome<String> {
        *self.deadline.lock().unwrap() = Instant::now() + Duration::from_secs(1);
        self.ctx.with(|cx| {
            let turn = || {
                host(&cx, "step")?.call::<_, ()>((event,))?;
                cx.drain_jobs().map_err(|_| rquickjs::Error::Exception)?;
                let late = || Instant::now() > *self.deadline.lock().unwrap();
                if late() {
                    return Err(rquickjs::Error::Exception);
                }
                host(&cx, "frame")?.call::<_, String>(())
            };
            turn().map_err(|e| failure(&cx, e))
        })
    }
}

/// The functions of the bundle live under one name, out of the way of the plugin's own.
fn host<'js>(cx: &Ctx<'js>, name: &str) -> rquickjs::Result<Function<'js>> {
    cx.globals().get::<_, Object>("__hermes")?.get(name)
}

/// Invoked before the application initializes. What a plugin throws goes to the parent, never to a log.
pub fn run() -> bool {
    fn serve() -> Option<()> {
        let mut input = io::stdin().lock();
        let mut output = io::stdout().lock();
        let source = String::from_utf8(read(&mut input, MAX_SOURCE).ok()?).ok()?;
        let config = String::from_utf8(read(&mut input, LIMIT).ok()?).ok()?;
        if config == r#"{"inspect":true}"# {
            let frame = Engine::inspect(&source).ok()?;
            return write(&mut output, frame.as_bytes(), LIMIT).ok();
        }
        drop(input);
        // The parent can disappear even while QuickJS is stuck draining jobs.
        let (send, events) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .spawn(move || {
                let mut input = io::stdin().lock();
                while let Ok(bytes) = read(&mut input, LIMIT) {
                    if send.send(bytes).is_err() {
                        return;
                    }
                }
                std::process::exit(0);
            })
            .ok()?;
        let mut work = || -> Outcome<()> {
            let engine = Engine::new(&source, &config)?;
            let mut event = String::from("{}");
            loop {
                let frame = engine.step(&event)?;
                write(&mut output, frame.as_bytes(), LIMIT).map_err(|e| e.to_string())?;
                let Ok(bytes) = events.recv() else { return Ok(()) };
                event = String::from_utf8(bytes).map_err(|e| e.to_string())?;
                if event == r#"{"kind":"stop"}"# {
                    let _ = engine.step(&event);
                    return Ok(());
                }
            }
        };
        if let Err(error) = work() {
            let last = serde_json::json!({ "errors": [error] }).to_string();
            write(&mut output, last.as_bytes(), LIMIT).ok()?;
        }
        Some(())
    }
    serve().is_some()
}

#[cfg(test)]
mod tests;
