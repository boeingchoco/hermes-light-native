# Architecture

    crates/hermes-client   the protocol: sign-in, HTTP, WebSocket, saved connections, transcript. No UI.
    crates/hermes-light    the window, drawn with GPUI. No protocol.
    assets                 icon, fonts, strings.json (every text in English and Korean)
    packaging              Windows build, installer script, licence collector, compiled shaders
    tools                  test gateway, live tests, window driver, installer check

## hermes-client

| Module | Job |
|---|---|
| `endpoint` | the server address and extra headers |
| `auth` | password, browser (PKCE over a loopback port) and token sign-in; `Keeper` renews tokens |
| `store` | saved connections, DPAPI, import from the official desktop app |
| `http` | REST; no redirects, errors with a stable reason |
| `rpc`, `cursor` | the WebSocket driver: dialling, heartbeat, subscriptions, replay |
| `client`, `api`, `wire` | the public calls and the events for the window |
| `transcript` | turns stored rows and live events into rows to draw; pure, without IO or clock |

The network runs on a small tokio runtime. The window runs on GPUI's executor, so every public `async fn` can be awaited
from any executor. Dropping the last `Client` closes the socket and ends its tasks. A dropped future is cancelled, but a
request that has left may still take effect on the server.

### Staying continuous

A gateway numbers the events of each chat (`seq` within a `replay_epoch`). The driver keeps a cursor per open chat and
hands every event to the window once and in order:

1. After a reconnect `client.hello` names the last number seen per chat and gets what was missed.
2. A gap, a new epoch or `session.replay_gap` starts a *sync* of that chat: `session.resume` gives a snapshot,
   `session.events.since` the log. Events and calls that arrive meanwhile are held and follow in order.
3. When the log no longer reaches back far enough, the window gets `Resync` and reads the chat again.

### Never twice

`prompt.submit` carries a `submission_id` and `session.create` a `request_id`. The server recognises a repeat by them, so
the client repeats these calls as often as it needs. Calls without such an id (`session.steer`, `session.redirect`) are
never repeated by themselves: when their answer is lost, the user decides.

Answers to approvals carry the `prompt_id` and the generation of the turn that asked. An answer that comes too late
cannot reach a later turn.

## hermes-light

`Root` shows either `Connect` or a `Workspace`. A `Workspace` belongs to one connection and holds the `Sidebar` and some
open `Chat`s, of which one is on the screen. A `Chat` owns its `Transcript`, its `Composer` and the cards of `prompts.rs`.
`Workspace::pump` hands the events of the client over in batches, once per frame.

Formulas: `transcript/math.rs` decides which dollar signs of an answer belong to a formula and hands the text on with
every other one escaped, because the markdown parser would pair those of two prices. `math.rs` of the window lays a
formula out with RaTeX and draws the outlines of the glyphs as an SVG. GPUI's text system cannot do it: on Linux it
refuses the fonts of large brackets, which have no letter `m`.

`prefs.rs` keeps settings and drafts in `settings.json`. `strings.json` is compiled in; `t("key")` picks the language.

## Windows

The exe is built on Linux with [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) for `x86_64-pc-windows-gnullvm`.
`build-windows.sh` refuses an exe that imports a DLL Windows does not ship.

`packaging/shaders` holds GPUI's HLSL shaders in compiled form, because the build of GPUI calls `fxc.exe`, which runs only
on Windows. They belong to the pinned GPUI version. After an update, compile them again with `shaderc.c` (built by
llvm-mingw, run under Wine beside Microsoft's `d3dcompiler_47.dll`).
