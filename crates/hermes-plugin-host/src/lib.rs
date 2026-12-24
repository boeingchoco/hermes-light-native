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
const LIMIT: usize = 512 << 10;
const BUNDLE: &str = include_str!("../js/bundle.js");

pub fn hash(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

#[derive(Serialize, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    Tick,
    Signal { value: String },
    Slot { value: Value },
    Activate { id: u32 },
    Close { value: String },
    Reply { id: u32, ok: bool, value: Value },
    Gateway { value: String },
    Language { value: String },
    Click { id: u32 },
    Change { id: u32, value: Value },
    Stop,
}

#[derive(Debug, Deserialize)]
pub struct Declaration {
    pub id: Option<String>,
    pub enabled: bool,
    pub capabilities: Option<Vec<String>>,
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
    pub storage: Option<Value>,
    pub declaration: Option<Declaration>,
    pub missing: Vec<String>,
    pub calls: Vec<Call>,
    pub listens: Vec<String>,
    #[serde(skip)]
    pub click: Option<Instant>,
    next: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct Node {
    pub id: u32,
    pub tag: String,
    #[serde(default)]
    pub children: Vec<Node>,
    #[serde(flatten)]
    pub props: serde_json::Map<String, Value>,
}
impl Node {
    fn valid(&self, seen: &mut HashSet<u32>, depth: usize) -> bool {
        depth <= 32
            && self.tag.len() <= 80
            && seen.len() < 2048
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
            || result.missing.iter().any(|v| v.len() > 128)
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
impl Engine {
    fn fresh() -> rquickjs::Result<Self> {
        let rt = Runtime::new()?;
        rt.set_memory_limit(64 << 20);
        rt.set_max_stack_size(768 << 10);
        let deadline = Arc::new(Mutex::new(Instant::now() + process::START));
        let clock = deadline.clone();
        rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > *clock.lock().unwrap())));
        let ctx = Context::full(&rt)?;
        ctx.with(|cx| cx.eval::<(), _>(BUNDLE))?;
        Ok(Self { ctx, deadline })
    }

    fn inspect(source: &str) -> rquickjs::Result<String> {
        Self::fresh()?.ctx.with(|cx| cx.globals().get::<_, Function>("inspect")?.call((source,)))
    }

    fn new(source: &str, config: &str) -> rquickjs::Result<Self> {
        let engine = Self::fresh()?;
        let ctx = &engine.ctx;
        let loader = ctx.with(|cx| -> rquickjs::Result<_> {
            cx.globals().get::<_, Function>("prepare")?.call::<_, ()>((source,))?;
            let shim: Function = cx.globals().get("shim")?;
            let mut loader = BuiltinLoader::default();
            for name in MODULES {
                loader.add_module(name, shim.call::<_, String>((name,))?);
            }
            Ok(loader)
        })?;
        ctx.runtime().set_loader(Exact, loader);
        ctx.with(|cx| {
            let (module, promise) = Module::declare(cx.clone(), "plugin.js", source)?.eval()?;
            promise.finish::<()>()?;
            let plugin: Object = module.get("default")?;
            cx.globals().get::<_, Function>("start")?.call::<_, ()>((plugin, config))
        })?;
        Ok(engine)
    }

    fn step(&self, event: &str) -> rquickjs::Result<String> {
        *self.deadline.lock().unwrap() = Instant::now() + Duration::from_secs(1);
        self.ctx.with(|cx| {
            cx.globals().get::<_, Function>("step")?.call::<_, ()>((event,))?;
            cx.drain_jobs().map_err(|_| rquickjs::Error::Exception)?;
            if Instant::now() > *self.deadline.lock().unwrap() {
                return Err(rquickjs::Error::Exception);
            }
            cx.eval::<String, _>("frame()")
        })
    }
}

/// Invoked before the application initializes. Never print an exception or plugin input.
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
        let engine = Engine::new(&source, &config).ok()?;
        let mut event = String::from("{}");
        loop {
            let frame = engine.step(&event).ok()?;
            write(&mut output, frame.as_bytes(), LIMIT).ok()?;
            let bytes = events.recv().ok()?;
            event = String::from_utf8(bytes).ok()?;
            if event == r#"{"kind":"stop"}"# {
                break;
            }
        }
        let _ = engine.step(r#"{"kind":"stop"}"#);
        Some(())
    }
    serve().is_some()
}

#[cfg(test)]
mod tests;
