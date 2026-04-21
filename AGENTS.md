# AGENTS.md

## Project overview
- Name: `dirsync`
- Language: Rust (edition 2021)
- Type: Cross-platform CLI for compare/diff/merge of two code directories
- UI: Interactive terminal UI with `ratatui`

## Current scope implemented
- Fast directory comparison using:
  - file name/path
  - modification time
  - SHA-256 hash
- Text diff support
- Binary file detection
- Git-history-aware decisions (works even with unrelated repos)
- Sync modes:
  - `--dry-run`
  - `--auto`
  - `--force-left`
  - `--force-right`
  - default interactive TUI mode

## Repository layout
- `src/main.rs`: entry point and mode dispatch
- `src/cli.rs`: CLI argument parsing (`clap`)
- `src/scanner.rs`: directory walking, hashing, binary detection
- `src/diff.rs`: diff computation and merge attempt logic
- `src/git_history.rs`: git repo discovery and per-file timeline/history
- `src/merge.rs`: file copy/delete operations for sync modes
- `src/ui.rs`: Ratatui interactive interface

## Useful commands
- Build release:
  - `cargo build --release`
- Build debug:
  - `cargo build`
- Helper script:
  - `./build.sh` (release)
  - `./build.sh --debug` (debug)
- Run CLI:
  - `cargo run -- <LEFT> <RIGHT>`
  - `cargo run -- --dry-run <LEFT> <RIGHT>`
  - `cargo run -- --auto <LEFT> <RIGHT>`

## Dependencies in use (Cargo.toml)
- `clap` (derive)
- `ratatui`
- `crossterm`
- `walkdir`
- `sha2`, `hex`
- `git2`
- `similar`
- `anyhow`
- `chrono`

## Notes for future agents
- Prioritize existing crates/patterns already present in this repo.
- Keep CLI behavior aligned with README usage and shortcuts.
- Preserve cross-platform behavior (Linux/macOS/Windows).
- Avoid introducing new dependencies unless clearly needed.
- If adding new validation workflows (fmt/clippy/tests), document exact commands here.
