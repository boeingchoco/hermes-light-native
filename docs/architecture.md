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
| `plugins` | plugins of an agent and their catalogue: typed calls and answers |
| `screen` | what a desktop half may ask the gateway for; `screen::local`: its files, choices and stored values on this PC |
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

The same goes for every call that changes a plugin. It fails at once while the connection is away, and when its answer is
lost the window says so and reads the list again. Only reading calls (`list`, `inspect`, `check`, the catalogue) may be
repeated. An install names the commit that `inspect` read; when the source has moved since, the gateway refuses and the
window asks again.

Answers to approvals carry the `prompt_id` and the generation of the turn that asked. An answer that comes too late
cannot reach a later turn.

## hermes-light

`Root` shows either `Connect` or a `Workspace`. A `Workspace` belongs to one connection and holds the `Sidebar` and some
open `Chat`s, of which one is on the screen. A `Chat` owns its `Transcript`, its `Composer` and the cards of `prompts.rs`.
`Workspace::pump` hands the events of the client over in batches, once per frame.

### Plugins

The page about plugins (`plugins/page.rs`) takes the place of the active chat while it is open. `plugins/store.rs` belongs to
the `Workspace` and owns the lists and every running change, so an install goes on and is reported when the page or its
dialog is closed. `plugins/desktop.rs` connects inventory rows and catalogue entries to the workspace's local screens.
The catalogue download uses a separate HTTPS client without gateway headers or redirects. It reads a full commit
from raw.githubusercontent.com. Acorn reads static declarations in a disposable worker. Dynamic defaults stay
off. Installation publishes a directory with the reviewed file and its origin by one rename after confirmation.

### Themes

Views read their colours from `Tokens`. `theme/` decides what is in there:

| Module | Job |
|---|---|
| `model`, `color` | a theme in the JSON shape of the desktop app's `DesktopTheme`, and its colour arithmetic |
| `registry` | all themes and which one is chosen; the built-in ones are `assets/themes.json` |
| `saved` | the choice per connection and profile, installed themes, known skins |
| `accent`, `vscode`, `skin` | make a theme from another accent, a VS Code theme, a skin of the server |
| `sync` | when a skin of the server is taken over |
| `font` | the chat font, which the server keeps as `desktop.font_family` of a profile |
| `tokens`, `code` | the colours to draw with, and their contrast |

The default theme is drawn by hand: its `Tokens` are written down in `tokens.rs`. For every other theme they follow from
its palette as in the style sheets of the desktop app. Where a palette is too weak for text to be read (a contrast of 4.5,
or 3 for faint text), the text colour moves towards white or black. The tests go through all built-in themes.

A theme can come from four places. When a name is taken twice, built-in themes win, then installed ones, then skins of
servers, then themes that a plugin contributed with `theme::contribute`. What is needed to draw the chosen one is in the
settings, so the first frame after a start has the right colours before the server has answered.

Every profile has its own theme and mode, and one without gets the last choice, first the last one on its connection. The
desktop app keeps the choice of the default profile in the place of that last one, so there a choice in another profile
changes the default one too.

A server names the skins of its profiles in its greeting and in `skin.changed`. The greeting never overrides a choice of
the user. A change that comes later does, as the user, or Hermes on their behalf, has just made it. The style sheet in a
skin (`customCSS`) needs a browser engine and is ignored.

`hermes-client::marketplace` downloads extensions from the VS Code Marketplace, only when the user asks. It reads the theme
files in memory and never runs or stores anything else of them.

`tools/themes.mjs` makes `assets/themes.json` from the sources of the desktop app.

### Settings

`prefs.rs` keeps settings and drafts in `settings.json`. `strings.json` is compiled in; `t("key")` picks the language.

## Windows

The exe is built on Linux with [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) for `x86_64-pc-windows-gnullvm`.
`build-windows.sh` refuses an exe that imports a DLL Windows does not ship.

`packaging/shaders` holds GPUI's HLSL shaders in compiled form, because the build of GPUI calls `fxc.exe`, which runs only
on Windows. They belong to the pinned GPUI version. After an update, compile them again with `shaderc.c` (built by
llvm-mingw, run under Wine beside Microsoft's `d3dcompiler_47.dll`).

## Local plugin workers

`hermes-plugin-host` runs a local desktop plugin in a child of the same executable. The hidden worker entry runs
before logging, the Windows instance check, GPUI or the client. It loads the committed React bundle and resolves
only React, its JSX runtimes, the SDK and its status module. There is no Node, OS module or HTTP client in the host
crate. To regenerate the bundle, see `crates/hermes-plugin-host/js/rebuild.sh`.

The parent owns up to twelve children. Each pipe starts a frame with a little-endian u32 length. The source is
limited to 16 MiB, other frames to 512 KiB. At most one turn is in flight. The parent sleeps between events and
timer deadlines. It allows ten seconds for startup and two seconds for a turn. QuickJS interrupts a turn after one second.
The next turn begins only when the window has taken the last frame, so a busy window slows a plugin down and
loses nothing. The parent coalesces pending edits and keeps shutdown independent of queue capacity. QuickJS separately limits heap, stack
and execution time. This is crash and hang isolation plus "no doors". It is not an operating system sandbox.
Only plugins on the user's own computer may run.

The workspace owns `plugin_screens`. `hermes-client::screen::local` holds the files and rules, so that the tests of the
client run them on Windows too. It discovers the app's own `desktop-plugins` before the read-only one of the full app.
That lies in the data folder `store::desktop_home` finds: `HERMES_HOME` without a profile, else `%LOCALAPPDATA%\hermes`
on Windows and `~/.hermes` elsewhere. A duplicate stays inactive. Settings remembers the source, folder name and SHA-256.
Discovery reads bytes without evaluating them. Before starting a worker the app reads the source again and checks
the digest. Switching profiles drops the workers. JSON storage is limited to 128 KiB (bytes of UTF-8) per plugin,
connection and profile under `plugin-data`. The window's thread only keeps the newest values; `plugin_screens/values.rs`
writes them beside it, at most twice a second, and once more when the app ends. When that fails the plugin goes on and
its row says so. Plugin code cannot pick a filename. Settings and accessory views use the same React
tree. Native fields belong to the window, keyed by worker and node.

A child can request JSON below its own plugin path. The client builds the path from checked segments, supplies
the profile, caps writes at 64 KiB and replies at 256 KiB, and sends once, even on 401. The reply reaches the plugin
as it is: hiding fields by name took token counts from plugins and could not stop a server part anyway. Only ping, gateway.ping
and a narrowed model.options are available over RPC. The window sends selected event types without payloads.
The parent checks a recent click on the matching pipe before clipboard writes and link prompts. The prompt
shows the browser address. Notifications stay in the window. Worker generations fence asynchronous results.

The window keeps routes separate from the active chat. Panes, workspaces and popovers share a closable sheet.
A plugin gets the centre or the sheet only with a frame that answers a click of the user or within a second after one of
its key bindings (`policy::place`). Anything else is refused and the plugin is told that its page is closed. While it
has the place, it may change what it shows there. The page about plugins lies above every route, so a plugin can always
be switched off. A route covers the chat: a turn that ends below it stays unread, questions become notifications, and a
bar above the route leads back to a chat that waits for an answer.
Ctrl+Shift+J searches commands. Plugins may use Ctrl+Alt+letter outside composition. Theme contributions go
through the same registry as other themes and are removed when a worker stops.

The two composer strips share the same worker. Draft reads always return null. A write requires a fresh click,
a matching visible editor and no active input composition. Submit returns a promise for the native decision.
The window rechecks the worker and chat before sending exactly the displayed text. A text for the draft or for sending
is refused when the user would not see all of it (`policy::all_visible`): characters that Unicode calls default ignorable
or format characters, joiners and variation selectors outside an emoji, more than four empty lines in a row or a gap of
more than 80 columns. That also refuses the zero-width characters that Persian and some Indian scripts use. The window
says when it refuses one. It takes no local attachments,
never interprets a slash command and queues behind a running turn.

The chat offers a contribution for an empty transcript (the fresh draft uses the address `new`).
Only finished assistant text can offer a directive. The original markdown stays visible. A named button
sends the chosen directive, its parsed attributes and this session ID to the first registered renderer.
There is one open card per worker. A ticket binds its result to that source, session and row.
Parsing skips fenced blocks and lines containing backticks, and caps bodies at 2048 bytes.

The native renderer reconstructs SVG from basic geometry, numeric coordinates, bounded path data and flat
paint values. Current colour follows the active theme. No plugin XML or external references reach the SVG
loader. A frame may show at most twelve pictures. They are decoded beside the window's thread, one at a time per element.
GPUI keeps every picture until it is told to drop it, so each row owns its decoded pictures and drops them when they
change, when their element leaves the tree and when the plugin stops.

An image must be an embedded PNG or JPEG. Its media type must match its bytes. The app checks the encoded
length (128 KiB), dimensions (1024 per axis) and pixel count (262144) before handing it to GPUI.
The renderer cannot retrieve a file or fetch a URL supplied as an image source.

The installer gives each copy a fresh installation ID. It records consent against that ID, folder and digest
outside the plugin directory before publishing the directory by rename. Copying an origin file alone grants
nothing. A new install gets a fresh decision and can still use the data left by a removed version.
The host reserves one of its twelve slots before loading source bytes for a worker. An ending worker keeps its slot
until the process is gone, and a start waits up to five seconds for one. Reading a declaration has a slot of its own.

A desktop half runs and calls its server part under the `id` in its file, which can differ from the name of the
catalogue entry. It is installed under that id. The question then shows the id and the server part it leads to.
An id that is no safe file name, belongs to a plugin shipped with Hermes or is in use on this PC is refused.
