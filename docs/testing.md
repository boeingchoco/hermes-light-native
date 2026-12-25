# Testing

## Without a server

    cargo test --workspace

`crates/hermes-client/tests/transcript_replay.rs` feeds recorded gateway traffic (`tests/fixtures/*.jsonl`) through the
transcript. The names in the recordings are made up. `tests/connection.rs` plays a gateway frame by frame (`tests/gateway`),
so that races around a reconnect happen in every run. Tests named `live_*` skip themselves without a server.

## Against a real gateway

A checkout of Hermes Agent v1.1.0 or later and [uv](https://docs.astral.sh/uv/) are enough. A mock model answers, so
no account and no key is needed, and `~/.hermes` is not touched. CI runs them with v1.1.1 and with v1.1.0, the oldest
server that the app works with.

    git clone --depth 1 --branch v1.1.1 https://github.com/NousResearch/hermes-agent ~/hermes-agent
    (cd ~/hermes-agent && uv sync --locked --no-dev --extra web --python 3.14)
    HERMES_AGENT=~/hermes-agent tools/live-tests.sh

A single server for trying things by hand:

    export HERMES_AGENT=~/hermes-agent
    tools/test-server/server.sh start play 18800 gated manual      # prints address, user and password
    tools/test-server/server.sh restart play                        # like a crash
    tools/test-server/server.sh stop play

`live_plugins` makes a git repository with a harmless plugin beside the home of the test server and installs, sets up,
switches, updates and removes it. It needs a server on the same computer. It also asks for every list that the screen
of a plugin may read.

Words in a message steer the mock model, for example `LONG`, `SLOW`, `THINK`, `FAIL` or `CALL(tool)[{…}]`; see the top of
`tools/test-server/mock_llm.py`. After `ECHO` and a line break (Shift+Enter) it repeats the rest of the message as its
answer, so any markdown can be tried.

## The window

    cargo build -p hermes-light --features driver
    tools/ui.sh /tmp/window.png <<'X'
    find label:"Connect"
    X

`tools/ui.sh` runs the Linux window on a virtual screen, sends it clicks and keys, and takes pictures.

## Windows

CI builds the installer on Linux and runs `tools/try-installer.ps1` with it on Windows Server: install, start, second
start, install over it, remove. It keeps a picture of the window as an artifact.

What a server cannot show is in [windows-checklist.md](windows-checklist.md).

The workspace tests also check the committed plugin bundle, module restrictions, tree and pipe limits, and a real child
with an endless promise chain. `tests/places.rs` rescans with twelve running plugins. The Windows job of CI runs the
tests of `hermes-client` and `hermes-plugin-host`, but not those that start a child or draw. Normal builds need no npm.
To change the bundle, run `npm ci --ignore-scripts` and `./rebuild.sh` in `crates/hermes-plugin-host/js`. Commit the
sources, lock, notices, bundle and digest together.

For an isolated window, point `HERMES_HOME` and `HERMES_LIGHT_DATA` at two new folders. Copy the unchanged examples in
`crates/hermes-plugin-host/fixtures` into `$HERMES_HOME/desktop-plugins` as `hello-runtime/plugin.js` and
`radio/plugin.js`. Sign in to the test gateway. Both entries start off in Plugins (Ctrl+Shift+P). Use Settings → Plugins
for their pages. Enable Hello Runtime, switch its chip to the icon and restart. Enable Radio, open Chillsynth, pin
Nightride and type `dark`. Expect Darksynth, an offline search hint and no sound, and after Play a line about sound in
the row of Radio. With the app closed, change a byte in the example. Check that it stays off.

For navigation checks, put the Board fixture at `board/plugin.js`. Enable it in Plugins. Search for
`cards` with Ctrl+Shift+J, open the result and try the pane and workspace. Ping should show Connected
on a test gateway. Rejected call should say that cli.exec is not available, in the view and in the row of the plugin.
Choose Board Ocean in Settings. Turn off Board and check that its theme, sidebar entry and commands disappear.

Enable the Writer fixture. Click Draft, then Insert. Check the two paragraphs. Request send must show only
“Only this text”. Cancel and check the editor again. Neither paragraph should be lost or sent.

Three more fixtures cover what plugins draw with. Gallery has a style sheet of its own, every kind of field, icons,
shapes, a table and markdown. Planner has cards, tabs, a list with menus, a dialog, a card in the status strip and the
list of chats. Rough breaks in every way a plugin can: a note stands in the place of each broken part and the rest goes
on. Look at them in light, dark and Board Ocean, in both languages, in a window 520 px wide and with the text size at
175 %.

While a page of Board covers a chat, let the mock model ask for an approval, on a gateway started with `manual`:
`CALL(terminal)[{"command":"rm -rf /tmp/x"}]`. A bar above the page leads to the question. Ctrl+Shift+P shows the
Plugins page above the page of Board. With `sleep 7` in a first `CALL` there is time to open the dialog or a menu of
Planner before the approval comes: the approval must be seen at once, the dialog stays away, and a sheet or a menu comes
back after the answer. In a window 800 px wide, Ctrl+Shift+P must hide the sheet of Gallery, and show its switch.

With Reader enabled, a fresh draft should show New notebook. For a directive test use a throwaway mock
reply containing `::note{title="Check the charts"}`. The text stays in the answer. Click the Reader
button to see the note below it. A user message containing the same text must have no such button.

Enable Chart in a fresh chat. Its trend line and endpoint use SVG geometry. The four-colour square is a
small embedded PNG. Switch modes and check that the baseline follows the text colour.
