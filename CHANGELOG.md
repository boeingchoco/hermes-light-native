# Changelog

All notable changes, newest first. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
The app has the version of the Hermes Agent release it is made for.

## [Unreleased]

## [1.1.1] - 2026-12-25

For Hermes Agent 1.1.1. Servers from v1.1.0 on still work. This is the first version with a published installer. It also
has everything that [the changelog](https://github.com/boeingchoco/hermes-light-native/blob/main/CHANGELOG.md) lists for
1.1.0.

### Hermes Agent 1.1.1

- Signing out ends the login on servers that name it in a header, as 1.1.1 does.
- Words sent into a running answer are recognised by the name that the server gives them. Without that, they stayed on the
  screen as perhaps not sent when only the answer of the server got lost.
- Messages that waited and that the server stores as one no longer appear a second time after a failed answer, or when
  the chat is opened in the middle of it.
- A message that another device sends into an open chat appears when its turn starts, with its files and pictures.
- The card of a delegation counts its tasks: how many have ended, how many run and how many wait for a free place.
- The screens of plugins can read which tasks of a delegation have ended.

### Answers

- Files that an answer names with `MEDIA:` appear where they are named: pictures in the text, other files as a chip that
  saves the file where you choose. Before, the path was shown as text.
- Copying an answer that begins with indented code keeps the indentation of its first line.
- Notes, tips and warnings in answers (`> [!NOTE]` and the like) have an icon, a title and a colour.
- Formulas in answers (`$x^2$` in a line, `$$x^2$$` on its own) are drawn. Prices such as "$5 to $10" stay text, and a
  formula that cannot be drawn shows what the agent wrote.

### Themes

- The 14 themes of the desktop app, each in light and dark. The look so far is one of them, Hermes Portal, and stays the
  default.
- Another accent for any theme: seven swatches or a colour of your own.
- Color themes from the VS Code Marketplace, the clipboard or a file.
- Theme and mode are saved for each agent. An agent without its own gets the last choice.
- A skin that is set on the server, also by Hermes in a chat, changes the look here too. Connecting never replaces a theme
  you chose.
- `/skin` lists the themes or changes to another, and Ctrl+Shift+X switches between light and dark.
- The chat font of the desktop app: any font of this computer, kept on the server for each agent.
- The settings have pages now.

### Plugins

- A page for the plugins of the agent, opened from the sidebar, the settings or with Ctrl+Shift+P. It lists what is
  installed, with search and filter, and switches plugins on and off.
- The catalogue of plugins with search, categories and tiers.
- Install from the catalogue or a git address. The app first shows the source, the commit and the rights, and installs
  exactly that commit. When the scan of the server objects, it shows why.
- Updates for one plugin or all, automatic updates, uninstall, and the settings of a plugin with its keys.
- When a plugin needs a restart of the gateway, the page says so and offers it. It names the other agents it would stop.
  When the server process that the app talks to has to start anew, the page says what to do there.
- Install a pinned desktop screen separately from the catalogue. Enabled screens can add themes.
- Enable local desktop plugin screens in Plugins: pages in the sidebar, panes, settings, commands (Ctrl+Shift+J), menus,
  dialogs, status chips and controls around the message box, drawn natively with the plugin's styles and your theme.
- A part of a plugin that breaks shows a note in its place. The rest of the plugin and the window go on.
- Enabled screens can use their own gateway API and see the lists of chats, projects, agents and scheduled jobs with
  their names. The question before the switch says so, and that a name can be the first words of a message or a task.
  Texts of chats, previews and prompts of jobs stay out.
- The page about plugins and every question in a chat come before the sheets, menus and dialogs of plugins.
- Transcript cards and views for an empty chat. Sending a plugin message requires confirmation.
- SVG shapes, charts and embedded PNG and JPEG images in plugin views.

## [1.1.0] - not published

The first version, for Hermes Agent 1.1.0.

- Remote client for Hermes gateways from v1.1.0 on: sign-in, chats, approvals, attachments, notifications, settings
- English and Korean
- Windows installer without administrator rights

Two reviews of the first build led to the changes below. "Before" means that build.

### Security

- Links in answers open only when they lead to a web page. Before, a click could start a program or open a network share.
  Any other link shows its real address, which can be copied.
- An imported sign-in goes only to the server it was made for.
- Removing a machine asks first and signs out on the server too. A sign-out ends the access token as well.
- Extra headers typed for an `https` address are cleared when the address becomes `http`.
- The session token no longer appears in the address of the live connection when the server can do without.

### Approvals and questions

- An approval shows what is being allowed: recipients, account, folder or website, risk, the computer it runs on, the file
  change. Scheduled jobs are listed and can be allowed one by one.
- In a card with several questions Enter goes to the next one. Before, it sent the card and skipped the rest.
- Answers given on another device are shown and no longer overwritten. A question that was answered elsewhere does not come
  back after a reconnect.
- Password requests that name no command are shown.

### Messages

- Messages the server has not taken survive closing the window and a crash, and can be sent again without running twice.
- After a start the window tells about unsent messages in chats that are not on the screen.
- An edited message that does not get through is given back, also after closing the window. Before, the new words were
  gone.
- When a chat is deleted on another device, the text and files that were not sent yet move to a new chat.
- Text sent while an answer runs is on the screen at once. If the reply of the server gets lost, the message says that it
  may have arrived.
- The window asks before it closes when an unsent file would be lost.
- An answer the server could not store stays on the screen.
- `/steer` steers and no longer cuts the answer short.
- A chat is not read-only for ever after one failed attempt to open it.
- Several fixes for lost, doubled or misplaced lines after a reconnect.
- An answer that repeated itself and was stopped keeps its "stopped" mark.
- "Send again" for a message the server did not keep gives the text back when files were attached to it. Before, it did
  nothing.

### Windows

- Korean input: a syllable that is still being composed no longer turns up in the next message or another field, and
  Shift+Enter and Ctrl+Enter keep it.
- Escape in a menu closes the menu and does not stop the answer. Arrow keys work in menus.
- A second notification of the same chat appears. Notifications have the app icon. Questions in chats of other
  apps raise one too while the chat is open here.
- A picture that comes with its file is attached once. BMP, TIFF and SVG pictures from the clipboard become PNG.
- When no window can be opened, the app says why and ends instead of staying in the background.
- Settings and drafts are saved at log-off. A file that another program holds for a moment is written a little later.
- The window comes back on the right screen with mixed scaling.
- Starting the app again right after closing it opens one window, with the last drafts.
- The installer speaks English where Windows is neither Korean nor English.

### Changed

- The project moved from a branch of a Hermes Agent fork to a repository of its own.
- Changing the language takes effect at once. Problems with a typed address are told in Korean too.
- Long tool output draws faster, and the log stays below 4 MB.
