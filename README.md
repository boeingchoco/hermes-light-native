# Hermes Light Native

English | [한국어](README.ko.md)

[Hermes Agent](https://github.com/NousResearch/hermes-agent) is an AI agent that lives on your own server. Hermes
Light Native is a small Windows program to talk to it from your PC. It is written in Rust and draws its window on the
GPU with [GPUI](https://crates.io/crates/gpui), without a browser engine inside. The agent itself stays on the server:
nothing runs on the PC but the window.

This is a community project. It is not made or supported by Nous Research.

![A chat in Hermes Light Native](docs/images/chat.png)

## What it does

- Chats with search, pinning, archive, profiles, and the chats of other channels such as Telegram and cron to read
- Streaming answers with thoughts, tool calls, tables, code and diffs
- Approvals, questions and password prompts, also as Windows notifications
- Messages while an answer runs: correct it, steer it, or queue for later
- Files and pictures by picker, drag and drop, or paste
- Slash commands, model and effort choice, undo, edit, branch, compress
- Plugins of the agent: switch on and off, set up, update, remove, and install from the catalogue or a git address after
  a look at what they may do
- Sign-in by password, browser, or token, and extra headers for a proxy in front of the server
- Goes on where it was after sleep, a change of network or a restart of the server
- The themes of the desktop app in light and dark, with another accent if you like, and colour themes from the VS Code
  Marketplace
- English and Korean

It does not start or install Hermes on the PC, and it has no voice, file browser or scheduler. For those use the
official desktop app or the web dashboard.

## Install

1. Download `Hermes-Light-Native-Setup-<version>-x64.exe` from the
   [latest release](https://github.com/boeingchoco/hermes-light-native/releases/latest) and run it. It needs no
   administrator rights. Windows 10 1903 or later, 64-bit.
2. The file is not code-signed, so SmartScreen may warn at the first start: choose *More info*, then *Run anyway*.
   `SHA256SUMS` in the release lets you check the download first:
   `Get-FileHash .\Hermes-Light-Native-Setup-<version>-x64.exe`.
3. Enter the address of your Hermes server and sign in. Connections saved in the official desktop app can be imported.

The server needs Hermes Agent v1.1.0 or later, with `hermes serve` (or the dashboard) reachable from the PC. Put HTTPS
or a private network such as Tailscale between the two.

There is no automatic update. To update, run the new setup over the old one; settings stay.

| | |
|---|---|
| Program | `%LOCALAPPDATA%\Programs\HermesLightNative` |
| Settings, saved connections, log | `%APPDATA%\HermesLightNative` (`HERMES_LIGHT_DATA` changes it) |
| Sign-in tokens and extra headers | encrypted with DPAPI for your Windows account |

It installs beside the official desktop app and shares nothing with it.

## Desktop plugin screens

Plugins (Ctrl+Shift+P) lists local screens. Settings → Plugins shows their settings. The app reads
`desktop-plugins/<name>/plugin.js` in the data folder of the full desktop app on this computer (`%LOCALAPPDATA%\hermes` or your `HERMES_HOME`).
A screen found there starts off. Changed code needs your permission again. Run only plugins you trust.
A separate process protects the window from a stuck plugin. It has no operating system sandbox.

The window draws the pages, panes, menus and dialogs of a plugin natively, with its own styles and the colours of your
theme. A screen can add themes, pages in the sidebar, commands, settings, status chips and controls around the message
box. Sending a message requires confirmation. An enabled plugin sees the lists of your chats, projects, agents and
scheduled jobs with their names. It cannot read a chat, but a name can be the first words of one. Opening a card shares
the selected directive and session ID with its plugin.

There is no browser inside: video, sound, canvas, embedded web pages and pictures from the web do not work. The page about
plugins lists what a plugin asked for and did not get.

## Known limits

- Not code-signed, no automatic update, no support for PAC proxy scripts.
- A theme sets colours only. Fonts that a theme would load from the web and the style sheet of a server skin are ignored.
- Local plugin screens support what most plugins use of the desktop SDK, but no web page and none of the full app's own
  views. Some layouts differ. Plugin commands open with Ctrl+Shift+J.
- Notifications come from chats that were opened since the start. The list marks the others when they wait for an answer.
- Built and tested on Linux and on Windows Server in CI. Input methods, notifications and mixed monitor scaling are
  checked by hand, see [the Windows checklist](docs/windows-checklist.md).

## Build

    cargo run -p hermes-light            # Linux window, for development
    cargo test --workspace

    sudo apt-get install libclang-18-dev  # Ubuntu 24.04, for Windows QuickJS bindings
    eval "$(packaging/get-tools.sh ~/.cache/hermes-light-tools)"
    packaging/build-windows.sh dist      # Windows exe and installer, built on Linux

More in [CONTRIBUTING.md](CONTRIBUTING.md), [docs/architecture.md](docs/architecture.md) and
[docs/testing.md](docs/testing.md). Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## License

[MIT](LICENSE). Icon and interface texts come from Hermes Agent, © Nous Research, under the same licence. The fonts
Pretendard, JetBrains Mono, Oswald and those of KaTeX are under the SIL Open Font License, see `assets/fonts`. The
licences of all Rust packages inside the program are installed with it.
