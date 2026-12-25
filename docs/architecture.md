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
| `download` | a file on this computer that appears only when it is whole |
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
window asks again. Of an entry of the catalogue the gateway takes only the name. So `install_plugin` and `update_plugin`
look the entry up right before the call and send no yes for another one, and compare again afterwards.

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

### Plugins

The page about plugins (`plugins/page.rs`) takes the place of the active chat while it is open. `plugins/store.rs`
belongs to the `Workspace` and owns the lists and every running change, so an install goes on and is reported when the
page or its dialog is closed. `plugins/due.rs` keeps what waits for a restart, per agent and per process, until the app
has restarted the gateway, a greeting names another `replay_epoch`, or the user says that it happened.
`plugins/listing.rs` drops a list that was asked for before the last change. What a plugin or the catalogue says about
itself is shown with `ui::visible_line` and `ui::visible_text`, and long lists are cut with the number of what is left
out, but never the rights in a review. `plugins/desktop.rs` connects inventory rows and catalogue entries to the
workspace's local screens. The catalogue download uses a separate HTTPS client without gateway headers or redirects. It
reads a full commit from raw.githubusercontent.com. Acorn reads static declarations in a disposable worker. Dynamic
defaults stay off. Installation publishes a directory with the reviewed file and its origin by one rename after
confirmation.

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

A theme of an extension is known by the id of the extension, one from a file by the path of the file. Both take the place
of what came from there before, and every other theme with a name that is taken gets a number. Names, descriptions and
publishers come from strangers: views show them with `ui::visible_line`, which spells out what nobody sees, and
`ui::visible_in_markdown` keeps them from being read as Markdown.

A theme can take a while to arrive. It is always saved, but only chosen when the user is still in the same profile and
has not picked or asked for another one since (`theme::Wish`).

Every profile has its own theme and mode, and one without gets the last choice, first the last one on its connection. The
desktop app keeps the choice of the default profile in the place of that last one, so there a choice in another profile
changes the default one too.

A server names the skins of its profiles in its greeting and in `skin.changed`. The greeting never overrides a choice of
the user. A change that comes later does, as the user, or Hermes on their behalf, has just made it. The style sheet in a
skin (`customCSS`) needs a browser engine and is ignored.

`hermes-client::marketplace` downloads extensions from the VS Code Marketplace, only when the user asks. It reads the theme
files in memory and never runs or stores anything else of them. The limits are those of the desktop app: 40 MiB for the
package, 64 theme files, 16 MiB for each and 64 MiB for all of them. A pasted or opened theme has at most 16 MiB too.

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

The parent owns up to twelve children. Each pipe starts a frame with a little-endian u32 length. The source is limited
to 16 MiB, other frames to 1 MiB. At most one turn is in flight. The parent sleeps between events and timer deadlines.
It allows ten seconds for startup, thirty for reading a declaration and two for a turn. QuickJS interrupts a turn after
one second. The next turn begins only when the window has taken the last frame, so a busy window slows a plugin down and
loses no frame. Up to 32 events and 32 replies wait. Edits of a field replace each other, and changes of the state are
merged field by field. A change that finds no place is told later, and a reply always has one, so a promise settles.
Timers run in turns of their own that never carry a click. Shutdown does not depend on the queue. QuickJS separately
limits heap, stack and execution time. This is crash and hang isolation plus "no doors". It is not an operating system
sandbox. Only plugins on the user's own computer may run.

The workspace owns `plugin_screens`. `hermes-client::screen::local` holds the files and rules, so that the tests of the
client run them on Windows too. It discovers the app's own `desktop-plugins` before the read-only one of the full app.
That lies in the data folder `store::desktop_home` finds: `HERMES_HOME` without a profile, else `%LOCALAPPDATA%\hermes`
on Windows and `~/.hermes` elsewhere. A duplicate stays inactive. Settings remembers the source, folder name and
SHA-256. Discovery reads bytes without evaluating them. Before starting a worker the app reads the source again and
checks the digest. Switching profiles drops the workers. JSON storage is limited to 128 KiB (bytes of UTF-8) per plugin,
connection and profile under `plugin-data`. The values of an installed screen also belong to its repository and folder,
so another project that takes a free name starts empty. The window's thread only keeps the newest values;
`plugin_screens/values.rs` writes them beside it, at most twice a second, and once more when the app ends. When that
fails the plugin goes on and its row says so. Plugin code cannot pick a filename. Settings and accessory views use the
same React tree. Native fields belong to the window, keyed by worker and node.

### A page without a browser

The child runs React with a renderer of its own (`js/render.js`). The plugin gets elements with parents, classes,
listeners and a measured box (`js/dom.js`), but only its own ones: there is no document of the app behind them. Timers,
`localStorage`, `URL`, `crypto`, observers, `BroadcastChannel` and `Intl` for English and Korean are written for this
(`js/window.js`, `js/intl.js`) and end with the plugin. What cannot work, such as `fetch` or `AudioContext`, is
`undefined`, so a plugin that asks first finds its other way. An `Audio` refuses to play and a canvas has no context, as
in a browser that does not know the format. The row of the plugin lists what it asked for and did not get, and the
errors in it. Of the SDK there is what published plugins use. Views of the desktop app itself, portraits of agents, its
colour arithmetic, the model catalogue and the web page in a frame are missing. Every contribution has an error
boundary: when one throws, a note with the name of the plugin stands in its place and the others go on. The same holds
for timers, listeners and promises.

A frame is a tree of plain nodes. Styles come along as looks: the classes of an element, and what its inline style and
the style sheets of the plugin (`js/sheet.js`: simple selectors, variables, `@media` widths, `:hover`) come to. The
window turns both into one typed `Style` (`plugin_screens/style`). A utility class becomes the declarations it stands
for and goes through the same parser, family by family instead of by a list of names. Unknown values are left out,
numbers are bounded, colours follow the theme: the variables of the desktop app and the names of shadcn are read from
`Tokens` at the time of drawing. The readers of lengths and colours call themselves for what stands in brackets, so
`is_tame` bounds the length and the depth of every value first, whatever the worker has checked. Lucide and Codicon
names map to the packaged icons, unknown ones to a neutral shape.

These are approximations, not a layout engine for the web:

- `em`, `ch` and percentages of a font size count from 13 px text. One colour for all edges of a border.
- A grid of columns that share the width, of fixed ones, or of as many as fit. The last line of the latter stretches.
  Columns as wide as their content are estimated from the length of the text.
- Gradients have two colours. Transitions, animations except a spinning icon, letter spacing and transforms are ignored.
- The colours of the Tailwind palette are mixed from its middle tone.
- `Intl` knows English and Korean, UTC and the zone of the computer. Some spacing and rarer styles differ.
- `requestAnimationFrame` runs up to 30 times a second. A box is known one frame after an element is drawn.
- A plugin can scroll to a place, to the end or to an element. It does not hear where the user has scrolled to. One that
  follows its newest line does so until the user scrolls up.

A field belongs to the window, with its caret and the text in composition. It counts its edits. A value of the plugin
replaces the text only when it answers the last edit, so typing never jumps back, and never during a composition. Escape
goes to the field first and leads out of the page the second time.

### What a plugin sees and may do

The window tells a plugin its look (size, colours, language, theme names) and the facts of `host.state`: the connection,
the profile, the ID, folder, model and token counts of the open chat, and whether it runs. The chat counts only when it
belongs to the agent in use, because the plugins of a new agent start before its chat is open. All of this goes into the
start of every plugin, which has a limit of 1 MiB, so nothing in it may grow with what other plugins bring. Events
arrive by name, without payload.

`host.request` takes the reading methods in `hermes-client::lists`: the lists of chats, projects, agents, subagents and
scheduled jobs, and `session.info` and `session.usage`. Each has a list of parameters with their types; an unknown one
is refused. Each answer is built anew from a list of fields. Previews of messages, prompts of jobs, paths of scripts and
the text of chats are not among them. Names are, as the app shows them, and they can hold words of the user: the gateway
names a chat after its first message until a model finds a title, and a job without a name after the first 50 characters
of its prompt. Where the answer shows that, the ID of the job stands for its name. Of the goal of a subagent the first
line is left, 120 characters at most. `session.usage` is answered from `session.info`, because gateways refuse the old
name. `ping`, `gateway.ping` and a narrowed `model.options` work as well. The question before a plugin is switched on
says that it sees these lists.

A child can request JSON below its own plugin path. The client builds the path from checked segments, supplies
the profile, caps writes at 64 KiB and replies at 256 KiB, and sends once, even on 401. The reply reaches the plugin
as it is, and an error with its status: hiding fields by name took token counts from plugins and could not stop a server
part anyway. Up to four requests of a plugin run at a time and ten start in a second; 32 more wait in the child.

`Event::cause` says what a frame answers. Only a click, a command, a key binding, a choice in a list or Enter in a field
gives a plugin the centre, the sheet (`policy::place`) or a popup over the window (`Kept::take`). A right click gives it
a menu. For everything else the plugin is told that its page is closed, and a popup is drawn in its place inside the
surface of the plugin. While a plugin has a place, it may change what it shows there. A popup is granted as what it was:
a menu that becomes a dialog needs another click. Popups carry the name of their owner and close with Escape or a click
beside them. Clipboard writes, links, theme changes, opening a chat and starting one need a click as well, one of them
per click. A link shows its address first, also one in a text (`Screens::follow`). Notifications stay in the window.
Worker generations fence asynchronous results.

`Own` is what of the app has the window: the page about plugins, a question in the chat, or a dialog. Under the first two
no sheet and no popup is drawn, and a click brings up none. Dialogs of plugins end, the rest comes back afterwards. A
dialog of the app only hides popups, which GPUI draws last. The list of commands is one of the app and stays available on
the page about plugins.

The page about plugins lies above every route, so a plugin can always be switched off. A route covers the chat: a turn
that ends below it stays unread, questions become notifications, and a bar above the route leads back to a chat that
waits for an answer. Entries of plugins stand below "Plugins" in the sidebar. The strip at the lower edge is one line;
it shows the name of a plugin under the pointer. In a window narrower than 56 rem the sheet lies over the chat.

Ctrl+Shift+J searches commands. Plugins may use Ctrl+Alt+letter outside composition. Theme contributions go
through the same registry as other themes and are removed when a worker stops.

The two composer strips share the same worker. Draft reads always return null. A write requires a fresh click, a
matching visible editor and no active input composition. Submit returns a promise for the native decision. The window
rechecks the worker and chat before sending exactly the displayed text. A text for the draft or for sending is refused
when the user would not see all of it (`policy::all_visible`): characters that Unicode calls default ignorable or format
characters, joiners and variation selectors outside an emoji, more than four empty lines in a row or a gap of more than
80 columns. That also refuses the zero-width characters that Persian and some Indian scripts use. The window says when
it refuses one. It takes no local attachments, never interprets a slash command and queues behind a running turn.

The chat offers a contribution for an empty transcript (the fresh draft uses the address `new`).
Only finished assistant text can offer a directive. The original markdown stays visible. A named button
sends the chosen directive, its parsed attributes and this session ID to the first registered renderer.
There is one open card per worker. A ticket binds its result to that source, session and row.
Parsing skips fenced blocks and lines containing backticks, and caps bodies at 2048 bytes.

`plugin_screens/shapes.rs` writes an SVG anew from known shapes, gradients and text with checked numbers and colours. No
XML, address or script of a plugin reaches the SVG reader; unknown parts are left out. A picture is drawn for the size
the layout gives it. All pictures of a plugin together may take 1.5 million points. They are decoded beside the window's
thread, one at a time per element.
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
