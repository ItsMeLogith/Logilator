# logilator-core

Logilator 16.1 position sizing in Rust. Sizing only: it places no orders and makes no network calls.

- `preview`: the live numbers of the browser calculator, without exchange rounding.
- `build_plan`: the order plan, rounded to the market's steps, with the liquidation check.

Test: `cargo test -p logilator-core`

Parity with the JavaScript (needs Node):
`node parity/generate.cjs <logilator dir> tests/fixtures/parity.json`
