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

Problems in the agent or the server belong to [Hermes Agent](https://github.com/NousResearch/hermes-agent).

## Desktop plugins

Enable only local plugins you trust. Each runs in a separate QuickJS process with only Windows system paths in its environment,
bounded pipes and no direct access from JavaScript to files, processes or the network. This is crash and
hang isolation plus "no doors". It is not an operating system sandbox. An engine vulnerability could give
a plugin the privileges of your account. The app never executes plugin code served by a gateway or web app.
