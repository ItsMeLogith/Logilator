//! Demo-trading orders for Project 2, ported from Logilator 16.1.
//!
//! Orders only ever go to demo trading (Bybit's demo address; OKX with its
//! simulated-trading header). Nothing is sent
//! without `review` first, and `place` refuses if the order would differ from
//! what was reviewed. An order request is never retried.

pub mod journal;
pub mod keys;
mod okx;

use logilator_core::{Fees, Instrument, Plan, Side, SizingError, Trade, build_plan};
use ring::hmac;
use serde_json::{Value, json};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEMO_URL: &str = "https://api-demo.bybit.com";
/// Public market data: demo trading shares the live market.
const MARKET_URL: &str = "https://api.bybit.com";
const RECV_WINDOW: &str = "10000";
/// Same safety buffer as Logilator, in percent.
pub const LIQ_BUFFER_PCT: f64 = 0.7;

/// API credentials. `Debug` never prints them.
#[derive(Clone)]
pub struct Keys {
    pub key: String,
    pub secret: String,
    /// OKX only; empty for Bybit.
    pub passphrase: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Venue {
    #[default]
    Bybit,
    Okx,
}

impl Venue {
    pub fn name(self) -> &'static str {
        match self {
            Venue::Bybit => "Bybit",
            Venue::Okx => "OKX",
        }
    }
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keys(hidden)")
    }
}

/// What the user asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub venue: Venue,
    /// `BTCUSDT` on Bybit, `BTC-USDT-SWAP` on OKX.
    pub symbol: String,
    pub short: bool,
    pub balance: f64,
    pub risk_pct: f64,
    pub entry: f64,
    pub stop_loss: f64,
    pub take_profit: f64,
}

/// The exact order the user is asked to confirm.
#[derive(Clone, Debug)]
pub struct Review {
    pub request: Request,
    pub plan: Plan,
    pub warnings: Vec<String>,
    /// Size as the exchange counts it, when that is not in coins.
    pub contracts: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Placed {
    pub order_id: String,
}

pub struct Client {
    http: reqwest::Client,
    trade_url: String,
    market_url: String,
    keys: Keys,
    venue: Venue,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Bybit V5 signature: HMAC-SHA256 of timestamp + key + window + payload.
fn sign(secret: &str, timestamp: &str, key: &str, payload: &str) -> String {
    let mac = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let message = format!("{timestamp}{key}{RECV_WINDOW}{payload}");
    hmac::sign(&mac, message.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Only letters and digits reach a URL.
fn check_symbol(symbol: &str) -> Result<(), String> {
    let ok = symbol.len() <= 30
        && symbol.ends_with("USDT")
        && symbol.bytes().all(|b| b.is_ascii_alphanumeric());
    ok.then_some(())
        .ok_or_else(|| "Only Bybit USDT perpetual markets can be traded.".to_string())
}

const UNKNOWN: &str = "The order may or may not have reached the exchange. Check your demo orders BEFORE trying again.";

fn result(reply: Value, what: &str) -> Result<Value, String> {
    let code = reply["retCode"].as_i64();
    if code == Some(0) {
        return Ok(reply["result"].clone());
    }
    Err(format!(
        "{what}: {} (Bybit code {})",
        reply["retMsg"].as_str().unwrap_or("unknown error"),
        code.map_or_else(|| "?".to_string(), |c| c.to_string()),
    ))
}

fn list(value: &Value) -> &[Value] {
    value["list"].as_array().map_or(&[], Vec::as_slice)
}

fn num(value: &Value) -> f64 {
    value.as_str().and_then(|s| s.parse().ok()).unwrap_or(0.0)
}

fn sizing_message(error: SizingError) -> &'static str {
    match error {
        SizingError::InvalidInput => "All values must be greater than zero.",
        SizingError::RiskExceedsBalance => "Risk cannot be more than 100% of the balance.",
        SizingError::WrongSide => {
            "Stop loss and take profit are on the wrong side of the entry (after tick rounding)."
        }
        SizingError::BelowMinimumQty => {
            "Size is below Bybit's minimum. Raise the risk or tighten the stop."
        }
        SizingError::AboveMaximumQty => "Size is above Bybit's maximum order size.",
        SizingError::LeverageTooHigh => "Needs more leverage than this market allows.",
        SizingError::LiquidationBeforeStop => {
            "Estimated liquidation comes before the stop loss. Lower the risk or widen the balance."
        }
    }
}

impl Client {
    pub fn demo(venue: Venue, keys: Keys) -> Self {
        match venue {
            Venue::Bybit => Self::with_urls(keys, DEMO_URL.into(), MARKET_URL.into()),
            Venue::Okx => Self {
                venue,
                ..Self::with_urls(keys, okx::URL.into(), okx::URL.into())
            },
        }
    }

    fn with_urls(keys: Keys, trade_url: String, market_url: String) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self {
            http,
            trade_url,
            market_url,
            keys,
            venue: Venue::Bybit,
        }
    }

    async fn send(&self, builder: reqwest::RequestBuilder) -> Result<Value, String> {
        let response = builder
            .send()
            .await
            .map_err(|e| format!("Could not reach Bybit ({}).", e.without_url()))?;
        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .map_err(|_| "Bybit's reply was cut off.".to_string())?;
        serde_json::from_str(&body).map_err(|_| match status {
            401 => "Bybit rejected the key (HTTP 401). Use a key made inside Demo Trading.".into(),
            403 => "Bybit blocked the request (HTTP 403): region, IP or rate limit.".into(),
            _ => format!("Unexpected reply from Bybit (HTTP {status})."),
        })
    }

    async fn public(&self, path: &str, query: &str) -> Result<Value, String> {
        let url = format!("{}{path}?{query}", self.market_url);
        self.send(self.http.get(url)).await
    }

    /// Local time corrected to Bybit's clock.
    async fn timestamp(&self) -> Result<String, String> {
        let reply = self.public("/v5/market/time", "").await?;
        let server = reply["time"].as_i64().unwrap_or_else(now_ms);
        Ok(server.to_string())
    }

    fn signed(
        &self,
        builder: reqwest::RequestBuilder,
        timestamp: &str,
        payload: &str,
    ) -> reqwest::RequestBuilder {
        builder
            .header("Content-Type", "application/json")
            .header("X-BAPI-API-KEY", &self.keys.key)
            .header("X-BAPI-TIMESTAMP", timestamp)
            .header("X-BAPI-RECV-WINDOW", RECV_WINDOW)
            .header(
                "X-BAPI-SIGN",
                sign(&self.keys.secret, timestamp, &self.keys.key, payload),
            )
    }

    async fn get(&self, path: &str, query: &str) -> Result<Value, String> {
        let timestamp = self.timestamp().await?;
        let url = format!("{}{path}?{query}", self.trade_url);
        self.send(self.signed(self.http.get(url), &timestamp, query))
            .await
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        let timestamp = self.timestamp().await?;
        let payload = body.to_string();
        let url = format!("{}{path}", self.trade_url);
        let builder = self.signed(self.http.post(url), &timestamp, &payload);
        self.send(builder.body(payload)).await
    }

    /// Confirms that Bybit demo accepts the key.
    pub async fn check_keys(&self) -> Result<(), String> {
        if self.venue == Venue::Okx {
            return self.okx_check_keys().await;
        }
        let reply = self.get("/v5/account/info", "").await?;
        result(reply, "Key check").map(|_| ())
    }

    async fn plan(&self, request: &Request) -> Result<Plan, String> {
        check_symbol(&request.symbol)?;
        let query = format!("category=linear&symbol={}", request.symbol);
        let reply = self.public("/v5/market/instruments-info", &query).await?;
        let info = result(reply, "Market lookup")?;
        let market = list(&info)
            .first()
            .ok_or("Bybit does not list this market.")?;
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        let tick_size = text(&market["priceFilter"]["tickSize"]);
        let qty_step = text(&market["lotSizeFilter"]["qtyStep"]);
        let instrument = Instrument {
            tick_size: &tick_size,
            qty_step: &qty_step,
            min_qty: num(&market["lotSizeFilter"]["minOrderQty"]),
            max_qty: num(&market["lotSizeFilter"]["maxOrderQty"]),
            min_leverage: num(&market["leverageFilter"]["minLeverage"]),
            max_leverage: num(&market["leverageFilter"]["maxLeverage"]),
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
        build_plan(
            &trade,
            &instrument,
            Fees::for_exchange("Bybit").1,
            LIQ_BUFFER_PCT,
        )
        .map_err(|e| sizing_message(e).to_string())
    }

    /// Account checks. An error blocks the order; the returned list warns.
    async fn preflight(&self, request: &Request, plan: &Plan) -> Result<Vec<String>, String> {
        let query = format!("category=linear&symbol={}", request.symbol);
        let mut warnings = Vec::new();

        let account = result(self.get("/v5/account/info", "").await?, "Account check")?;
        match account["marginMode"].as_str() {
            Some("ISOLATED_MARGIN") => {}
            Some(other) => {
                return Err(format!(
                    "Margin mode is {other}. Switch your Bybit demo account to Isolated Margin first."
                ));
            }
            None => return Err("Could not confirm Isolated Margin.".into()),
        }

        let positions = result(
            self.get("/v5/position/list", &query).await?,
            "Position check",
        )?;
        if list(&positions).iter().any(|p| p["positionIdx"] != 0) {
            return Err("Hedge mode is on. Switch Bybit to One-Way mode first.".into());
        }
        if list(&positions).iter().any(|p| num(&p["size"]) > 0.0) {
            return Err(format!(
                "You already have a position on {}.",
                request.symbol
            ));
        }
        let orders = result(
            self.get("/v5/order/realtime", &query).await?,
            "Open order check",
        )?;
        if !list(&orders).is_empty() {
            return Err(format!(
                "You already have open orders on {}.",
                request.symbol
            ));
        }

        let ticker = result(
            self.public("/v5/market/tickers", &query).await?,
            "Price lookup",
        )?;
        if let Some(t) = list(&ticker).first() {
            let entry: f64 = plan.entry.parse().unwrap_or(0.0);
            let (bid, ask) = (num(&t["bid1Price"]), num(&t["ask1Price"]));
            let takes = if request.short {
                bid > 0.0 && entry <= bid
            } else {
                ask > 0.0 && entry >= ask
            };
            if takes {
                warnings.push(
                    "Entry crosses the market: it fills at once and pays the taker fee.".into(),
                );
            }
        }
        warnings.push("The stop loss is a market order and can slip.".into());
        Ok(warnings)
    }

    pub async fn review(&self, request: Request) -> Result<Review, String> {
        if request.venue != self.venue {
            return Err("Wrong exchange for this connection.".into());
        }
        if self.venue == Venue::Okx {
            return self.okx_review(request).await;
        }
        let plan = self.plan(&request).await?;
        let warnings = self.preflight(&request, &plan).await?;
        Ok(Review {
            request,
            plan,
            warnings,
            contracts: None,
        })
    }

    /// Sends a reviewed order, once.
    pub async fn place(&self, review: Review) -> Result<Placed, String> {
        if review.request.venue != self.venue {
            return Err("Wrong exchange for this connection.".into());
        }
        if self.venue == Venue::Okx {
            return self.okx_place(review).await;
        }
        let request = &review.request;
        let plan = self.plan(request).await?;
        let seen = &review.plan;
        if (&plan.qty, &plan.entry, &plan.stop_loss, &plan.take_profit)
            != (&seen.qty, &seen.entry, &seen.stop_loss, &seen.take_profit)
            || plan.leverage != seen.leverage
        {
            return Err("The order changed since you reviewed it. Review it again.".into());
        }
        self.preflight(request, &plan).await?;

        let leverage = format!("{}", plan.leverage);
        let reply = self
            .post(
                "/v5/position/set-leverage",
                &json!({
                    "category": "linear",
                    "symbol": request.symbol,
                    "buyLeverage": leverage,
                    "sellLeverage": leverage,
                }),
            )
            .await?;
        // 110043: leverage already set
        if reply["retCode"] != 110043 {
            result(reply, "Could not set leverage")?;
        }

        let order = json!({
            "category": "linear",
            "symbol": request.symbol,
            "side": if request.short { "Sell" } else { "Buy" },
            "orderType": "Limit",
            "qty": plan.qty,
            "price": plan.entry,
            "timeInForce": "GTC",
            "positionIdx": 0,
            "reduceOnly": false,
            "tpslMode": "Partial",
            "takeProfit": plan.take_profit,
            "tpTriggerBy": "LastPrice",
            "tpOrderType": "Limit",
            "tpLimitPrice": plan.take_profit,
            "stopLoss": plan.stop_loss,
            "slTriggerBy": "LastPrice",
            "slOrderType": "Market",
            "orderLinkId": format!("p2-{}", now_ms()),
        });
        let reply = self
            .post("/v5/order/create", &order)
            .await
            .map_err(|e| format!("{UNKNOWN} ({e})"))?;
        let placed = result(reply, "Bybit rejected the order")?;
        Ok(Placed {
            order_id: placed["orderId"].as_str().unwrap_or("").to_string(),
        })
    }
}

#[cfg(test)]
mod tests;
