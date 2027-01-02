//! Compares the Rust sizing with results produced by Logilator's JavaScript.
//! Regenerate with `node parity/generate.cjs <logilator dir> tests/fixtures/parity.json`.

use logilator_core::*;
use serde_json::Value;

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

#[test]
fn matches_logilator_javascript() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/parity.json")).unwrap();
    assert!(cases.len() >= 3_000);
    for (i, c) in cases.iter().enumerate() {
        let t = &c["t"];
        let trade = Trade {
            side: if t["mode"] == "long" {
                Side::Long
            } else {
                Side::Short
            },
            balance: num(&t["balance"]),
            risk_amount: num(&t["riskAmt"]),
            entry: num(&t["entry"]),
            stop_loss: num(&t["stopLoss"]),
            take_profit: num(&t["takeProfit"]),
        };
        let m = &c["m"];
        let inst = Instrument {
            tick_size: m["tick"].as_str().unwrap(),
            qty_step: m["step"].as_str().unwrap(),
            min_qty: num(&m["minQty"]),
            max_qty: num(&m["maxQty"]),
            min_leverage: 1.0,
            max_leverage: num(&m["maxLev"]),
        };

        match build_plan(&trade, &inst, Fees::default(), 0.7) {
            Ok(p) => {
                let js = &c["plan"];
                assert!(
                    !js.is_null(),
                    "case {i}: Rust accepted, JS said {}",
                    c["error"]
                );
                for (rust, key) in [
                    (&p.entry, "entry"),
                    (&p.stop_loss, "stopLoss"),
                    (&p.take_profit, "takeProfit"),
                    (&p.qty, "qty"),
                ] {
                    assert_eq!(rust, js[key].as_str().unwrap(), "case {i}: {key}");
                }
                for (rust, key) in [
                    (p.notional, "notional"),
                    (p.leverage, "leverage"),
                    (p.risk, "risk"),
                    (p.gross_profit, "grossProfit"),
                    (p.net_profit, "netProfit"),
                    (p.loss_with_fees, "lossWithFees"),
                    (p.liquidation, "liqEst"),
                ] {
                    assert!(
                        close(rust, num(&js[key])),
                        "case {i}: {key} {rust} != {}",
                        js[key]
                    );
                }
            }
            Err(e) => assert_eq!(c["error"], format!("{e:?}"), "case {i}"),
        }

        let js = &c["preview"];
        match preview(&trade, Fees::default()) {
            Ok(p) => {
                assert!(!js.is_null(), "case {i}: preview should have failed");
                // Compare numbers within one unit of the last shown digit: JS and Rust
                // break exact rounding ties differently.
                let shown = |key: &str| -> f64 {
                    let s = js[key].as_str().unwrap();
                    let s = s.strip_prefix("1 : ").unwrap_or(s);
                    s.split([' ', 'x']).next().unwrap().parse().unwrap()
                };
                for (rust, key) in [
                    (p.notional, "notional"),
                    (p.margin + p.fee_reserve, "margin"),
                    (p.gross_profit, "profit"),
                    (p.risk_reward, "rr"),
                    (p.net_profit, "netProfit"),
                    (-p.net_loss, "netLoss"),
                ] {
                    assert!(
                        (rust - shown(key)).abs() <= 0.0051,
                        "case {i}: {key} {rust} != {}",
                        js[key]
                    );
                }
                assert_eq!(p.leverage, shown("leverage"), "case {i}: leverage");
                assert_eq!(
                    p.liquidation_before_stop, js["liqWarning"],
                    "case {i}: warning"
                );
            }
            Err(_) => assert!(js.is_null(), "case {i}: preview should have succeeded"),
        }
    }
}

#[test]
fn never_risks_more_than_requested() {
    let inst = Instrument {
        tick_size: "0.10",
        qty_step: "0.001",
        min_qty: 0.001,
        max_qty: 1000.0,
        min_leverage: 1.0,
        max_leverage: 100.0,
    };
    for risk in 1..500 {
        let trade = Trade {
            side: Side::Long,
            balance: 10_000.0,
            risk_amount: f64::from(risk),
            entry: 97_000.0,
            stop_loss: 96_300.0,
            take_profit: 99_000.0,
        };
        if let Ok(p) = build_plan(&trade, &inst, Fees::default(), 0.7) {
            assert!(
                p.risk <= trade.risk_amount + 1e-6,
                "{} > {}",
                p.risk,
                trade.risk_amount
            );
        }
    }
}

#[test]
fn rejects_bad_input() {
    let good = Trade {
        side: Side::Long,
        balance: 1000.0,
        risk_amount: 10.0,
        entry: 100.0,
        stop_loss: 99.0,
        take_profit: 102.0,
    };
    for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
        let t = Trade { entry: bad, ..good };
        assert_eq!(
            preview(&t, Fees::default()).unwrap_err(),
            SizingError::InvalidInput
        );
    }
    let t = Trade {
        risk_amount: 1001.0,
        ..good
    };
    assert_eq!(
        preview(&t, Fees::default()).unwrap_err(),
        SizingError::RiskExceedsBalance
    );
}
