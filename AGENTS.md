# Notes for coding agents

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/architecture.md](docs/architecture.md) first. In short:

- `crates/hermes-client` has no UI and `crates/hermes-light` has no protocol. Keep it that way.
- The app must work with an unmodified Hermes gateway from v1.1.0 on. Check what the server really does in its source
  before you change what the client sends.
- Never repeat a call that the server cannot recognise as a repeat. `submission_id` and `request_id` exist for that.
- Never log message texts, addresses with secrets, headers or tokens.
- GPUI is pinned. Work around its problems from the app side instead of patching it. `packaging/shaders` belongs to
  the pinned version.
- The version in `Cargo.toml` is that of the official Hermes Agent release. Never raise it for fixes.
- Builds are heavy: one at a time, with few jobs.
- What was not tried on a real Windows PC is not known to work there. Say so.
