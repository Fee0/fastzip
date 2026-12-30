# fastzip

A parallel ZIP library and command-line tool in pure Rust. Goal: the fastest on any mix of files.

## Code style

- Write no code comments, with two exceptions:
  - A `// SAFETY:` comment on each `unsafe` block, saying why it is sound.
  - Short doc comments on the public API of `crates/fastzip`, only where they help a reader of docs.rs. Leave out what the name already says.
- Otherwise make the code say it:
  - Name things after what they mean: `compressed_len`, not `n`.
  - Move a step that needs explaining into a function whose name explains it.
  - Give magic numbers a named constant, with the unit in the name: `BLOCK_SIZE_BYTES`.
  - Use types to state rules: enums instead of flags, newtypes instead of bare integers that can be mixed up.
  - Put the reason for a surprising choice in a test name or the commit message.
- Put a module with submodules in `name.rs` beside its folder `name/`, never in `name/mod.rs`. Clippy enforces this.
- When you touch code that has any other comment, make the code clear enough to delete it.
- `bench/` is exempt from these comment rules.

## Core / CLI / GUI split

- `crates/fastzip` is the library: ZIP format, compression, scheduling and file I/O.
  - It never prints, parses arguments, reads environment variables or exits the process.
  - Clippy enforces this through `crates/fastzip/clippy.toml` and the lints in `lib.rs`.
  - Its public error types live in `error.rs` and use `thiserror`. Every fallible public function returns `fastzip::Result`.
  - It returns typed errors, and reports progress and accepts cancellation through its API.
- `crates/fastzip-cli` is a thin binary: arguments, output, progress display, Ctrl+C and exit codes.
  - It contains no ZIP or compression logic. If another program could use it, it belongs in the core.
- `crates/fastzip-gui` is the desktop app: windows, dialogs, settings and the messages between them.
  - The same rule applies: ZIP logic, naming rules and anything another program could use belong in the core.
- The CLI and the desktop app depend on the core, never the other way round, and never on each other.

## Dependencies

- Every dependency is defined once, in `[workspace.dependencies]` of the root `Cargo.toml`, with `default-features = false` and the features it needs. The packages only say `name.workspace = true`.
- A plain `cargo build` leaves out the desktop app. Build it with `-p fastzip-gui`.
- Everything we ship is pure Rust: no C code, including through dependencies.
- C libraries are allowed only in `bench/`, as references.
- The one exception is `fastzip-gui` on Linux, where windows need the system's Wayland or X11 libraries. The core and the CLI stay pure Rust everywhere, and so does the app on Windows and macOS.
- `cargo deny` enforces these rules and parts of the split above:
  - `deny.toml` covers the whole project: security advisories, licenses, sources, no C code, versions defined only in the root, and which package may use `clap`, `iced`, `sirocco`, `zmash` and others.
  - `deny.library.toml` lists every package the library may use, including indirect ones. Add to it only on purpose, never just to make the check pass.
  - Every ignored advisory needs a reason.

## Releases

- The library (`fastzip`) and the command-line tool (`fastzip-cli`) go to crates.io. The desktop app is only a download on GitHub.
- Describe what changed for users in `CHANGELOG.md`.

## Before every commit

Run these from the repository root. All must pass:

```
cargo fmt --all --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny --locked check
cargo deny --locked --manifest-path crates/fastzip/Cargo.toml --config deny.library.toml check bans
```

- `cargo deny` comes from `cargo install --locked cargo-deny`.
- If one fails, fix the cause. Don't commit, skip or ignore a test, or silence a warning to get past it.
- `bench/` is not part of the workspace: its adapters are separate packages, so that their dependencies don't mix.
