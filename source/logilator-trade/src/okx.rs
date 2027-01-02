//! OKX USDT swaps, demo trading only.
//!
//! OKX counts order size in contracts. Sizing is done in coins with steps made
//! of whole contracts, and converted once. Stop loss and take profit are
//! attached to the entry in the same request.

use crate::{Client, LIQ_BUFFER_PCT, Placed, Request, Review, UNKNOWN, num, sizing_message};
use logilator_core::{Fees, Instrument, Plan, Side, Trade, build_plan};
use ring::hmac;
use serde_json::{Value, json};

pub(crate) const URL: &str = "https://www.okx.com";

/// What turns a coin quantity into a contract count.
#[derive(Clone, Copy)]
struct Contract {
    value: f64,
    decimals: usize,
}

fn decimals(step: &str) -> usize {
    step.split_once('.')
        .map_or(0, |(_, f)| f.trim_end_matches('0').len())
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub(crate) fn sign(secret: &str, message: &str) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    base64(hmac::sign(&key, message.as_bytes()).as_ref())
}

/// Only `BASE-USDT-SWAP` reaches a URL.
fn check_symbol(symbol: &str) -> Result<&str, String> {
    symbol
        .strip_suffix("-USDT-SWAP")
        .filter(|base| !base.is_empty() && base.len() <= 20)
        .filter(|base| base.bytes().all(|b| b.is_ascii_alphanumeric()))
        .ok_or_else(|| "Only OKX USDT perpetual swaps can be traded.".to_string())
}

/// The first item of `data`, or OKX's own words for what went wrong.
fn data(reply: Value, what: &str) -> Result<Vec<Value>, String> {
    let items = reply["data"].as_array().cloned().unwrap_or_default();
    let item_code = items.first().and_then(|i| i["sCode"].as_str());
    if reply["code"] == "0" && item_code.is_none_or(|c| c == "0") {
        return Ok(items);
    }
    let detail = items
        .first()
        .and_then(|i| i["sMsg"].as_str())
        .filter(|m| !m.is_empty())
        .or_else(|| reply["msg"].as_str())
        .unwrap_or("unknown error");
    let code = item_code
        .filter(|c| *c != "0")
        .or_else(|| reply["code"].as_str())
        .unwrap_or("?");
    Err(format!("{what}: {detail} (OKX code {code})"))
}

impl Client {
    /// OKX timestamps come from its own clock.
    async fn okx_time(&self) -> Result<String, String> {
        let reply = self.public("/api/v5/public/time", "").await?;
        let ms = data(reply, "Time check")?
            .first()
            .and_then(|t| t["ts"].as_str()?.parse::<i64>().ok())
            .ok_or("OKX sent no time.")?;
        let time = chrono::DateTime::from_timestamp_millis(ms).ok_or("OKX sent a bad time.")?;
        Ok(time.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
    }

    /// A signed private request, always marked as demo trading.
    async fn okx(&self, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let time = self.okx_time().await?;
        let payload = body.map_or_else(String::new, Value::to_string);
        let method = if body.is_some() { "POST" } else { "GET" };
        let url = format!("{}{path}", self.trade_url);
        let builder = match body {
            Some(_) => self.http.post(url).body(payload.clone()),
            None => self.http.get(url),
        };
        let signature = sign(&self.keys.secret, &format!("{time}{method}{path}{payload}"));
        let builder = builder
            .header("Content-Type", "application/json")
            .header("x-simulated-trading", "1")
            .header("OK-ACCESS-KEY", &self.keys.key)
            .header("OK-ACCESS-PASSPHRASE", &self.keys.passphrase)
            .header("OK-ACCESS-TIMESTAMP", time)
            .header("OK-ACCESS-SIGN", signature);
        self.send(builder).await
    }

    async fn okx_account(&self) -> Result<Value, String> {
        let reply = self.okx("/api/v5/account/config", None).await?;
        data(reply, "Account check")?
            .into_iter()
            .next()
            .ok_or_else(|| "OKX sent no account details.".to_string())
    }

    pub(crate) async fn okx_check_keys(&self) -> Result<(), String> {
        self.okx_account().await.map(|_| ())
    }

    pub(crate) async fn okx_closed(&self) -> Result<Vec<Value>, String> {
        let path = "/api/v5/account/positions-history?instType=SWAP&limit=100";
        data(self.okx(path, None).await?, "Trade history")
    }

    async fn okx_plan(&self, request: &Request) -> Result<(Plan, Contract), String> {
        let base = check_symbol(&request.symbol)?;
        let query = format!("instType=SWAP&instId={}", request.symbol);
        let reply = self.public("/api/v5/public/instruments", &query).await?;
        let items = data(reply, "Market lookup")?;
        let market = items.first().ok_or("OKX does not list this market.")?;
        let text = |name: &str| market[name].as_str().unwrap_or("").to_string();
        let (value_text, lot_text) = (text("ctVal"), text("lotSz"));
        let value = num(&market["ctVal"]);
        let multiplier = market["ctMult"].as_str().unwrap_or("1");
        // Refuse anything where one contract is not simply `ctVal` coins.
        if text("ctType") != "linear" || text("ctValCcy") != base || multiplier != "1" {
            return Err("This contract type is not supported yet.".into());
        }
        let lot = num(&market["lotSz"]);
        if !(value > 0.0 && lot > 0.0) {
            return Err("OKX sent incomplete contract details.".into());
        }
        let step_decimals = decimals(&value_text) + decimals(&lot_text);
        let qty_step = format!("{:.*}", step_decimals, value * lot);
        let tick_size = text("tickSz");
        let instrument = Instrument {
            tick_size: &tick_size,
            qty_step: &qty_step,
            min_qty: num(&market["minSz"]) * value,
            max_qty: num(&market["maxLmtSz"]) * value,
            min_leverage: 1.0,
            max_leverage: num(&market["lever"]),
        };
        let trade = Trade {
            side: if request.short {
                Side::Short
            } else {
                Side::Long
            },
            balance: request.balance,
            risk_amount: request.balance * request.risk_pct / 100.0,
            entry: request.entry,
            stop_loss: request.stop_loss,
            take_profit: request.take_profit,
        };
        let plan = build_plan(
            &trade,
            &instrument,
            Fees::for_exchange("OKX").1,
            LIQ_BUFFER_PCT,
        )
        .map_err(|e| sizing_message(e).replace("Bybit", "OKX"))?;
        let contract = Contract {
            value,
            decimals: decimals(&lot_text),
        };
        Ok((plan, contract))
    }

    fn contracts(plan: &Plan, contract: Contract) -> Result<String, String> {
        let coins: f64 = plan.qty.parse().map_err(|_| "Bad quantity.")?;
        Ok(format!("{:.*}", contract.decimals, coins / contract.value))
    }

    async fn okx_preflight(&self, request: &Request) -> Result<Vec<String>, String> {
        let account = self.okx_account().await?;
        if account["posMode"] != "net_mode" {
            return Err("Switch your OKX demo account to net (one-way) position mode.".into());
        }
        if account["acctLv"] == "1" {
            return Err("Your OKX demo account is in spot mode. Enable futures mode first.".into());
        }
        let id = &request.symbol;
        let positions = self
            .okx(&format!("/api/v5/account/positions?instId={id}"), None)
            .await?;
        if data(positions, "Position check")?
            .iter()
            .any(|p| num(&p["pos"]) != 0.0)
        {
            return Err(format!("You already have a position on {id}."));
        }
        let orders = self
            .okx(&format!("/api/v5/trade/orders-pending?instId={id}"), None)
            .await?;
        if !data(orders, "Open order check")?.is_empty() {
            return Err(format!("You already have open orders on {id}."));
        }
        Ok(vec![
            "Isolated margin. The stop loss is a market order and can slip.".into(),
        ])
    }

    pub(crate) async fn okx_review(&self, request: Request) -> Result<Review, String> {
        let (plan, contract) = self.okx_plan(&request).await?;
        let warnings = self.okx_preflight(&request).await?;
        let contracts = format!(
            "{} contracts of {} {}",
            Self::contracts(&plan, contract)?,
            contract.value,
            check_symbol(&request.symbol)?
        );
        Ok(Review {
            request,
            plan,
            warnings,
            contracts: Some(contracts),
        })
    }

    pub(crate) async fn okx_place(&self, review: Review) -> Result<Placed, String> {
        let request = &review.request;
        let (plan, contract) = self.okx_plan(request).await?;
        let seen = &review.plan;
        if (&plan.qty, &plan.entry, &plan.stop_loss, &plan.take_profit)
            != (&seen.qty, &seen.entry, &seen.stop_loss, &seen.take_profit)
            || plan.leverage != seen.leverage
        {
            return Err("The order changed since you reviewed it. Review it again.".into());
        }
        self.okx_preflight(request).await?;

        let leverage = json!({
            "instId": request.symbol,
            "lever": format!("{}", plan.leverage),
            "mgnMode": "isolated",
        });
        let reply = self
            .okx("/api/v5/account/set-leverage", Some(&leverage))
            .await?;
        data(reply, "Could not set leverage")?;

        let order = json!({
            "instId": request.symbol,
            "tdMode": "isolated",
            "side": if request.short { "sell" } else { "buy" },
            "ordType": "limit",
            "px": plan.entry,
            "sz": Self::contracts(&plan, contract)?,
            "attachAlgoOrds": [{
                "tpTriggerPx": plan.take_profit,
                "tpOrdPx": plan.take_profit,
                "slTriggerPx": plan.stop_loss,
                // -1 closes at market
                "slOrdPx": "-1",
            }],
        });
        let reply = self
            .okx("/api/v5/trade/order", Some(&order))
            .await
            .map_err(|e| format!("{UNKNOWN} ({e})"))?;
        let items = data(reply, "OKX rejected the order")?;
        let order_id = items
            .first()
            .and_then(|i| i["ordId"].as_str())
            .unwrap_or("")
            .to_string();
        Ok(Placed { order_id })
    }
}

#[cfg(test)]
mod tests;
