# Logilator source

The desktop app: crypto charting with a position calculator, demo orders, a trade
journal and an AI assistant.

## Build

Install Rust from https://rustup.rs, then in this folder:

    cargo build --profile small

The program is written to `target/small/flowsurface.exe`; rename it to
`Logilator.exe`. Tests: `cargo test --workspace`.

## Layout

| Folder | Contents |
| --- | --- |
| `src/` | The app: windows, panes, pages and animations |
| `data/` | Settings, themes, layouts |
| `exchange/` | Exchange market data (MIT) |
| `indicator-engine/` | Indicators (Apache-2.0) |
| `logilator-core/` | Position sizing and fees |
| `logilator-trade/` | Bybit and OKX demo orders, journal |
| `logilator-ai/` | AI providers |

## Origin and changes

Based on Flowsurface 0.9.1 (https://github.com/flowsurface-rs/flowsurface),
GPL-3.0-or-later. Modified December 2026 to January 2027: Logilator design and
animations, position calculator, chart lines, demo trading, journal, Logic AI,
page tabs, new name and settings folder.

Fonts: Inter and JetBrains Mono, SIL Open Font License (`assets/fonts/`).
