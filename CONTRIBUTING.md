# Contributing

Bug reports and pull requests are welcome, in English or Korean.

## Reporting a bug

Say what you did, what happened, and the versions of the app, the server and Windows. The log is in
`%APPDATA%\HermesLightNative\logs\app.log`. It holds no messages, tokens or passwords, but it can hold the name of
your server: read it before you attach it. Security problems go to [SECURITY.md](SECURITY.md), not into an issue.

## Working on the code

Rust is pinned in `rust-toolchain.toml`. On Ubuntu the window needs these packages:

    sudo apt install libfontconfig-dev libfreetype-dev libwayland-dev libx11-xcb-dev libxcb1-dev \
      libxkbcommon-dev libxkbcommon-x11-dev libvulkan-dev

CI runs these, so run them first:

    cargo fmt --all
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

A build of the window takes several gigabytes of memory. `CARGO_BUILD_JOBS=4` helps on a small machine.

Where things are is in [docs/architecture.md](docs/architecture.md). How to test against a real server, drive the
window from a script, and what to try on Windows is in [docs/testing.md](docs/testing.md).

## Pull requests

- One subject per pull request. Say what was wrong for the user and why the change fixes it.
- A fix comes with a test that fails without it, if it can be tested without a window. For a visible change add a
  picture.
- Commit subjects follow [Conventional Commits](https://www.conventionalcommits.org): `fix(client): …`,
  `feat(ui): …`, `docs: …`.
- Every text on the screen is in `assets/strings.json` in English and Korean. If you do not speak one of them, say so
  in the pull request.
- Add a line to *Unreleased* in `CHANGELOG.md` when users notice the change.

## Releases

The app has the version of the Hermes Agent release it is made for. Fixes alone do not raise it.

1. After a new release of Hermes Agent, set its version in `Cargo.toml` (`cargo check` updates `Cargo.lock`) and turn
   *Unreleased* in `CHANGELOG.md` into that version, with the date. Run `tools/themes.mjs` with a checkout of that release
   for the built-in themes.
2. Go through [docs/windows-checklist.md](docs/windows-checklist.md) with the installer that CI built.
3. Tag the commit `vX.Y.Z` and push the tag. The `release` workflow builds the installer again, tries it on Windows
   and publishes it.
