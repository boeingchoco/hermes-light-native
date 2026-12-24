# Changelog

All notable changes, newest first. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), the
versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [1.1.1] - 2026-12-24

The first release from this repository. It fixes what two reviews of 1.1.0 found.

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
- Text sent while an answer runs is on the screen at once. If the reply of the server gets lost, the message says that it
  may have arrived.
- The window asks before it closes when an unsent file would be lost.
- An answer the server could not store stays on the screen.
- `/steer` steers and no longer cuts the answer short.
- A chat is not read-only for ever after one failed attempt to open it.
- Several fixes for lost, doubled or misplaced lines after a reconnect.

### Windows

- Korean input: a syllable that is still being composed no longer turns up in the next message or another field, and
  Shift+Enter and Ctrl+Enter keep it.
- Escape in a menu closes the menu and does not stop the answer. Arrow keys work in menus.
- A second notification of the same chat appears. Notifications have the app icon.
- A picture that comes with its file is attached once. BMP, TIFF and SVG pictures from the clipboard become PNG.
- When no window can be opened, the app says why and ends instead of staying in the background.
- Settings and drafts are saved at log-off. A file that another program holds for a moment is written a little later.
- The window comes back on the right screen with mixed scaling.
- The installer speaks English where Windows is neither Korean nor English.

### Changed

- The project moved from a branch of a Hermes Agent fork to a repository of its own.
- Changing the language changes every text at once.
- Long tool output draws faster, and the log stays below 4 MB.

## [1.1.0] - 2026-12-24

First version, built from `apps/light-native` in a fork of Hermes Agent. Not published as a release.

- Remote client for Hermes gateways from v1.1.0 on: sign-in, chats, approvals, attachments, notifications, settings
- English and Korean
- Windows installer without administrator rights

[Unreleased]: https://github.com/boeingchoco/hermes-light-native/compare/v1.1.1...main
[1.1.1]: https://github.com/boeingchoco/hermes-light-native/releases/tag/v1.1.1
[1.1.0]: https://github.com/boeingchoco/hermes-light-native/commit/1d11f184dac40fd8436b57fff68dd6cad78d41e7
