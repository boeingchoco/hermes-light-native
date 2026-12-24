# Security

Please report a security problem privately:
[Report a vulnerability](https://github.com/boeingchoco/hermes-light-native/security/advisories/new). Do not open a
public issue. Only the latest release gets fixes.

What the program promises:

- Tokens and secret headers go only to the server they belong to. Redirects are not followed.
- On Windows they are stored encrypted with DPAPI for the current user. They are never written to the log.
- Only `http` and `https` links open, and only after a click. Remote pictures in answers are not loaded.
- An approval names what it allows, and an answer reaches only the request it was given for.
- A plugin is installed only by a click on a dialog that names its source and its rights, and only at the commit that was
  read for that dialog. The agent half runs on the server. Keys entered in the gateway setup form go to the server
  and are neither kept nor logged here. An enabled desktop half runs on the PC. It can read the fields in its own views.
- An entry of the catalogue is read anew for that dialog and once more right before the install. A gap of one request
  remains, because the server takes only the name of the entry: if it changes in that moment, the app says so after the
  install. A yes to an update from the catalogue holds only for the commit that the question named, with the same gap.
  For a plugin from a git address the server does not name the commit that it scanned.

Problems in the agent or the server belong to [Hermes Agent](https://github.com/NousResearch/hermes-agent).

## Desktop plugins

Enable only local plugins you trust. Each runs in a separate QuickJS process with only Windows system paths in its
environment, bounded pipes and no direct access from JavaScript to files, processes or the network. This is crash and
hang isolation plus "no doors". It is not an operating system sandbox. An engine vulnerability could give a plugin the
privileges of your account. The app never executes plugin code served by a gateway or web app.

An enabled screen can use its own backend API on the connected profile, including writes. That backend can run powerful
code. Do not put credentials in plugin storage. It is ordinary local JSON. What an installed screen has stored stays
when you remove it, for the same plugin from the same repository and folder. Plugin responses are size limited and
otherwise passed on as they are, with whatever the backend puts into them. The question before an installation names
that backend when its name differs from the catalogue entry.

An enabled screen sees the lists of your chats, projects, agents, subagents and scheduled jobs, with names, folders,
models and token counts, and which chat is open. It sees the names as the app shows them, and a name can hold your own
words: a chat without a title is often named after its first message, a job after its prompt, and a subagent goes by the
first line of its task. The app hides the name of a job when it can tell that it is the start of the prompt. The text of
a chat, previews, prompts of jobs, paths of scripts and of profiles stay out, and a screen cannot change any of these
lists. There is no way for it to approve something, change settings of the agent or run a command. After a click it can
change the theme and light or dark mode. It could pass on what it sees through its own backend.

A plugin can edit a draft after a click. It cannot read the draft. Sending a proposed message needs confirmation each
time, and a text with invisible characters or large gaps is refused. A plugin opens a page, a sheet, a menu or a dialog
only when you click or press its key. While the page where you switch it off is open, none of them is drawn. While a
chat waits for your answer, only a page is, below a bar that leads to the question. Each of them shows the name of the
plugin, and Escape closes it. A link in the text of a plugin shows its address before it opens. Empty views can see the
session ID. Opening a transcript card shares its directive, including any attributes, and the current session ID with
the named plugin. Check the visible text before opening it.