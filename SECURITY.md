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
  read for that dialog. Its code runs on the server, never on the PC. Keys typed for it go to the server and are neither
  kept nor logged here.
- An entry of the catalogue is read anew for that dialog and once more right before the install. A gap of one request
  remains, because the server takes only the name of the entry: if it changes in that moment, the app says so after the
  install. A yes to an update from the catalogue holds only for the commit that the question named, with the same gap.
  For a plugin from a git address the server does not name the commit that it scanned.

Problems in the agent or the server belong to [Hermes Agent](https://github.com/NousResearch/hermes-agent).
