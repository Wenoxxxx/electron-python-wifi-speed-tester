# Wi-Fi Speed Tester

A desktop internet speed tester for Windows. Version 2 is rewritten in Rust with [Tauri 2](https://tauri.app/): one small native app, no Python, Node.js or local server needed at runtime.

## Features

- Measures ping, jitter, download and upload against Cloudflare's global speed test network (`speed.cloudflare.com`)
- Live trace of download and upload speed while the test runs
- Recent results saved on your computer, viewable offline
- Works offline: every asset (including the font) is bundled, and the app shows an "Offline" state instead of failing silently
- Light and dark theme following your Windows setting

## How it works

```
ui/ (HTML/CSS/JS, bundled)            src-tauri/ (Rust)
  app.js ── invoke("run_speedtest") ──▶ main.rs ─▶ speedtest.rs
        ◀── Channel<Progress> events ──            │
                                                   ▼
                                     speed.cloudflare.com/__down, /__up
```

- **Ping / jitter**: 10 small requests over a warm connection; median round-trip time and mean change between samples.
- **Download / upload**: 6 parallel streams for 10 seconds each. The first 2 seconds are ignored while connections ramp up, then speed = bytes transferred / time.
- **History**: the last 30 results are kept in the app's local storage.

## Project layout

| Path | Purpose |
|------|---------|
| `src-tauri/src/speedtest.rs` | Speed test engine + unit tests |
| `src-tauri/src/main.rs` | Tauri app and the `run_speedtest` command |
| `src-tauri/tauri.conf.json` | Window, security policy and installer settings |
| `ui/` | Interface (no build step) |

## Development

Prerequisites: [Rust](https://rustup.rs/) and the [Tauri prerequisites for Windows](https://tauri.app/start/prerequisites/) (WebView2 ships with Windows 10/11).

```bash
cargo install tauri-cli --version "^2"   # once

cd src-tauri
cargo tauri dev                      # run the app
cargo test                           # unit tests
cargo test -- --ignored              # live test against Cloudflare (needs internet)
cargo tauri build                    # installers in src-tauri/target/release/bundle/
```

`cargo run` inside `src-tauri` also works for a quick start without the Tauri CLI.

## Roadmap

- Pick a specific test server / show server location on a map
- Export history as CSV
- Auto-update via the Tauri updater plugin
- macOS and Linux builds

## License

See [LICENSE](LICENSE).
