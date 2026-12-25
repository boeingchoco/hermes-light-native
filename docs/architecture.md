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

### Plugins

The page about plugins (`plugins/page.rs`) takes the place of the active chat while it is open. `plugins/store.rs`
belongs to the `Workspace` and owns the lists and every running change, so an install goes on and is reported when the
page or its dialog is closed. `plugins/due.rs` keeps what waits for a restart, per agent and per process, until the app
has restarted the gateway, a greeting names another `replay_epoch`, or the user says that it happened.
`plugins/listing.rs` drops a list that was asked for before the last change. What a plugin or the catalogue says about
itself is shown with `ui::visible_line` and `ui::visible_text`, and long lists are cut with the number of what is left
out, but never the rights in a review. `plugins/desktop.rs` holds what the page says about plugins with a screen of
their own; this app does not run those.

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
