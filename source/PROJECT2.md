# Project 2

Flowsurface 0.9.1 (https://github.com/flowsurface-rs/flowsurface) with Logilator's position sizing.

Changes from Flowsurface (December 2026 to January 2027):
- `logilator-core`: position sizing ported from Logilator 16.1.
- "Position Calculator" pane. It can place Bybit and OKX demo orders.
- Entry, stop and target lines on a candlestick chart chosen in the calculator (off by default).
- Logilator design: theme, LOG logo, Inter and JetBrains Mono fonts (OFL), animations (`src/widget/motion.rs`).
- `logilator-trade`: Bybit and OKX DEMO orders with a review step; keys in the system keychain.
- Main, Logic AI and Journal pages behind a tab bar that hides itself (Tab key).
- `logilator-ai`: streaming chat with Groq, OpenRouter, NVIDIA and Cloudflare. It can
  fill in the calculator; it cannot place orders.
- Trade journal of closed demo trades, with notes, tags, ratings and CSV export.
- Fees in the calculator follow the chart's exchange.
- Own window title and settings folder (`project2`).

Licence: GPL-3.0-or-later (see LICENSE). The `exchange` crate is MIT and
`indicator-engine` is Apache-2.0.

Windows cross-build from Linux: `cargo rustc -Zbuild-std --profile small
--target x86_64-pc-windows-gnu --bin flowsurface`, linking
`scripts/packaging/windows/project2.rc` compiled with windres.
On Windows: `cargo build --profile small`.
