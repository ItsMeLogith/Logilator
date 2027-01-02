//! Trade journal: closed demo trades from the exchanges, with the user's notes.

use crate::{Client, Venue, num, result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub id: String,
    pub venue: String,
    pub symbol: String,
    pub long: bool,
    pub qty: f64,
    pub entry: f64,
    pub exit: f64,
    /// Realised profit after fees, USDT.
    pub pnl: f64,
    /// Opening and closing fees, when the exchange reports them.
    pub fees: Option<f64>,
    pub leverage: f64,
    pub liquidated: bool,
    pub closed_at: i64,
    /// The order as planned, when it was placed from this app.
    pub plan: Option<PlannedRisk>,
    /// `Some` when the user decided; `None` means automatic.
    pub breakeven: Option<bool>,
    pub rating: u8,
    pub tags: Vec<String>,
    pub note: String,
}

/// An order placed from the calculator, kept to compare the result with.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlannedRisk {
    pub venue: String,
    pub symbol: String,
    pub long: bool,
    pub entry: f64,
    pub stop_loss: f64,
    pub take_profit: f64,
    pub qty: f64,
    pub leverage: f64,
    /// USDT lost at the stop, before fees.
    pub risk: f64,
    pub risk_pct: f64,
    pub balance: f64,
    pub net_profit: f64,
    pub loss_with_fees: f64,
    pub placed_at: i64,
}

impl PlannedRisk {
    pub fn reward_to_risk(&self) -> Option<f64> {
        let risk = (self.entry - self.stop_loss).abs();
        (risk > 0.0).then(|| (self.take_profit - self.entry).abs() / risk)
    }
}

/// A trade is breakeven when it moved less than this share of the balance.
pub const BREAKEVEN_PCT: f64 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Win,
    Breakeven,
    Loss,
}

impl Entry {
    pub fn kind(&self) -> Kind {
        let by_sign = if self.pnl > 0.0 {
            Kind::Win
        } else if self.pnl < 0.0 {
            Kind::Loss
        } else {
            Kind::Breakeven
        };
        match self.breakeven {
            Some(true) => Kind::Breakeven,
            Some(false) => by_sign,
            None => {
                let small = match self.plan.as_ref().filter(|p| p.balance > 0.0) {
                    Some(p) => self.pnl.abs() < p.balance * BREAKEVEN_PCT / 100.0,
                    // without a balance: no bigger than the fees paid
                    None => self.pnl.abs() <= self.fees.unwrap_or(0.0),
                };
                if small { Kind::Breakeven } else { by_sign }
            }
        }
    }

    pub fn r_multiple(&self) -> Option<f64> {
        let plan = self.plan.as_ref().filter(|p| p.risk > 0.0)?;
        Some(self.pnl / plan.risk)
    }

    pub fn exit_reason(&self) -> Option<&'static str> {
        if self.liquidated {
            return Some("Liquidation");
        }
        let plan = self.plan.as_ref()?;
        const TOL: f64 = 0.0006;
        let reached = |level: f64, upward: bool| {
            if upward {
                self.exit >= level * (1.0 - TOL)
            } else {
                self.exit <= level * (1.0 + TOL)
            }
        };
        Some(if reached(plan.take_profit, self.long) {
            "Take profit"
        } else if reached(plan.stop_loss, !self.long) {
            "Stop loss"
        } else {
            "Manual or other"
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Journal {
    #[serde(default)]
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub plans: Vec<PlannedRisk>,
    /// Ids the user deleted, so a sync does not bring them back.
    #[serde(default)]
    pub deleted: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub trades: usize,
    pub wins: usize,
    pub breakeven: usize,
    pub losses: usize,
    pub total: f64,
    /// Gross profit over gross loss; `None` without any loss.
    pub profit_factor: Option<f64>,
    pub average_leverage: Option<f64>,
    pub average_risk_pct: Option<f64>,
    pub average_reward_to_risk: Option<f64>,
    /// Result as a share of the balance.
    pub average_gain_pct: Option<f64>,
    pub fees: Option<f64>,
    pub average_r: Option<f64>,
    pub best: Option<f64>,
    pub worst: Option<f64>,
}

impl Stats {
    pub fn share(&self, count: usize) -> f64 {
        if self.trades == 0 {
            0.0
        } else {
            count as f64 / self.trades as f64 * 100.0
        }
    }
}

fn average(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0u32), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / f64::from(n))
}

pub fn stats(list: &[&Entry]) -> Stats {
    let count = |kind| list.iter().filter(|e| e.kind() == kind).count();
    let plans = || list.iter().filter_map(|e| e.plan.as_ref());
    let gain: f64 = list.iter().map(|e| e.pnl.max(0.0)).sum();
    let loss: f64 = list.iter().map(|e| (-e.pnl).max(0.0)).sum();
    Stats {
        trades: list.len(),
        wins: count(Kind::Win),
        breakeven: count(Kind::Breakeven),
        losses: count(Kind::Loss),
        total: list.iter().map(|e| e.pnl).sum(),
        profit_factor: (loss > 0.0).then(|| gain / loss),
        average_leverage: average(list.iter().map(|e| e.leverage).filter(|l| *l > 0.0)),
        average_risk_pct: average(plans().map(|p| p.risk_pct).filter(|r| *r > 0.0)),
        average_reward_to_risk: average(plans().filter_map(PlannedRisk::reward_to_risk)),
        average_gain_pct: average(list.iter().filter_map(|e| {
            let balance = e.plan.as_ref()?.balance;
            (balance > 0.0).then(|| e.pnl / balance * 100.0)
        })),
        fees: list
            .iter()
            .any(|e| e.fees.is_some())
            .then(|| list.iter().filter_map(|e| e.fees).sum()),
        average_r: average(list.iter().filter_map(|e| e.r_multiple())),
        best: list.iter().map(|e| e.pnl).reduce(f64::max),
        worst: list.iter().map(|e| e.pnl).reduce(f64::min),
    }
}

/// Running total, oldest trade first, starting at zero.
pub fn equity(list: &[&Entry]) -> Vec<f32> {
    let mut trades = list.to_vec();
    trades.sort_by_key(|e| e.closed_at);
    let mut total = 0.0;
    std::iter::once(0.0)
        .chain(trades.iter().map(|t| {
            total += t.pnl;
            total as f32
        }))
        .collect()
}

impl Journal {
    /// A missing file is an empty journal; a damaged one is an error, so it
    /// is never overwritten.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| format!("The journal file is damaged: {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("Could not read the journal: {e}")),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("Could not save the journal: {e}");
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(fail)?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        // Written beside the file and renamed, so a crash cannot cut it short.
        let draft = path.with_extension("tmp");
        std::fs::write(&draft, bytes).map_err(fail)?;
        std::fs::rename(&draft, path).map_err(fail)
    }

    /// Adds trades not yet known, keeping what the user wrote. Newest first.
    pub fn merge(&mut self, trades: Vec<Entry>) -> usize {
        let mut added = 0;
        for mut trade in trades {
            if self.deleted.contains(&trade.id) || self.entries.iter().any(|e| e.id == trade.id) {
                continue;
            }
            trade.plan = self
                .plans
                .iter()
                .filter(|p| {
                    p.venue == trade.venue
                        && p.symbol == trade.symbol
                        && p.long == trade.long
                        && p.placed_at <= trade.closed_at + 60_000
                        && trade.closed_at - p.placed_at <= 30 * 86_400_000
                        && (p.entry - trade.entry).abs() <= p.entry * 0.005
                })
                .max_by_key(|p| p.placed_at)
                .cloned();
            self.entries.push(trade);
            added += 1;
        }
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.closed_at));
        added
    }

    pub fn delete(&mut self, ids: &[String]) {
        self.entries.retain(|e| !ids.contains(&e.id));
        self.deleted.extend_from_slice(ids);
    }
}

/// Loads, changes and saves in one step, one caller at a time.
pub fn update(path: &Path, change: impl FnOnce(&mut Journal)) -> Result<Journal, String> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut journal = Journal::load(path)?;
    change(&mut journal);
    journal.save(path)?;
    Ok(journal)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn bybit_trade(x: &Value) -> Entry {
    let reported = !x["openFee"].is_null() || !x["closeFee"].is_null();
    let exec = text(&x["execType"]).to_lowercase();
    Entry {
        id: format!("bybit:{}", text(&x["orderId"])),
        venue: "Bybit".into(),
        symbol: text(&x["symbol"]),
        // the side of the closing order
        long: x["side"] == "Sell",
        qty: num(&x["qty"]),
        entry: num(&x["avgEntryPrice"]),
        exit: num(&x["avgExitPrice"]),
        pnl: num(&x["closedPnl"]),
        fees: reported.then(|| num(&x["openFee"]).abs() + num(&x["closeFee"]).abs()),
        leverage: num(&x["leverage"]),
        liquidated: exec.contains("bust") || exec.contains("adl"),
        closed_at: num(&x["updatedTime"]) as i64,
        ..Entry::default()
    }
}

fn okx_trade(x: &Value) -> Entry {
    Entry {
        id: format!("okx:{}:{}", text(&x["posId"]), text(&x["uTime"])),
        venue: "OKX".into(),
        symbol: text(&x["instId"]),
        long: x["direction"] == "long",
        qty: num(&x["closeTotalPos"]),
        entry: num(&x["openAvgPx"]),
        exit: num(&x["closeAvgPx"]),
        pnl: num(&x["realizedPnl"]),
        fees: (!x["fee"].is_null()).then(|| num(&x["fee"]).abs()),
        leverage: num(&x["lever"]),
        closed_at: num(&x["uTime"]) as i64,
        ..Entry::default()
    }
}

impl Client {
    /// Closed trades on this demo account: about three months on Bybit, the
    /// latest hundred positions on OKX.
    pub async fn closed_trades(&self) -> Result<Vec<Entry>, String> {
        if self.venue == Venue::Okx {
            return Ok(self.okx_closed().await?.iter().map(okx_trade).collect());
        }
        const WEEK: i64 = 7 * 24 * 3_600_000;
        let now = crate::now_ms();
        let mut trades = Vec::new();
        for week in 0..13 {
            let end = now - week * WEEK;
            let mut cursor = String::new();
            for _page in 0..10 {
                let mut query = format!(
                    "category=linear&limit=100&startTime={}&endTime={end}",
                    end - WEEK + 1
                );
                if !cursor.is_empty() {
                    query = format!("{query}&cursor={cursor}");
                }
                let reply = self.get("/v5/position/closed-pnl", &query).await?;
                let page = result(reply, "Trade history")?;
                let items = crate::list(&page);
                trades.extend(items.iter().map(bybit_trade));
                cursor = text(&page["nextPageCursor"]);
                // Bybit sends the cursor already URL-encoded.
                if items.is_empty() || cursor.is_empty() {
                    break;
                }
            }
        }
        Ok(trades)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn trade(id: &str, pnl: f64, at: i64) -> Entry {
        bybit_trade(
            &json!({"orderId": id, "symbol": "BTCUSDT", "side": "Sell", "qty": "1",
            "avgEntryPrice": "100", "avgExitPrice": "102", "openFee": "0.02", "closeFee": "0.05",
            "leverage": "10", "closedPnl": pnl.to_string(), "updatedTime": at.to_string()}),
        )
    }

    fn with_plan() -> Journal {
        let mut journal = Journal::default();
        journal.plans.push(PlannedRisk {
            venue: "Bybit".into(),
            symbol: "BTCUSDT".into(),
            long: true,
            entry: 100.0,
            stop_loss: 99.0,
            take_profit: 102.0,
            risk: 10.0,
            risk_pct: 1.0,
            balance: 1000.0,
            placed_at: 5,
            ..PlannedRisk::default()
        });
        journal
    }

    #[test]
    fn merges_once_and_keeps_what_was_written() {
        let mut journal = with_plan();
        assert_eq!(journal.merge(vec![trade("a", 20.0, 10)]), 1);
        journal.entries[0].note = "good".into();
        let again = vec![trade("a", 20.0, 10), trade("b", -10.0, 20)];
        assert_eq!(journal.merge(again), 1);
        let a = &journal.entries[1];
        assert_eq!((a.note.as_str(), a.r_multiple()), ("good", Some(2.0)));
        assert_eq!(a.exit_reason(), Some("Take profit"));
        let list: Vec<&Entry> = journal.entries.iter().collect();
        let s = stats(&list);
        assert_eq!((s.trades, s.wins, s.losses), (2, 1, 1));
        assert_eq!((s.total, s.profit_factor), (10.0, Some(2.0)));
        assert_eq!((s.best, s.worst), (Some(20.0), Some(-10.0)));
        assert_eq!(s.average_reward_to_risk, Some(2.0));
        assert_eq!(s.average_gain_pct, Some(0.5));
        assert_eq!(equity(&list), vec![0.0, 20.0, 10.0]);
    }

    #[test]
    fn small_results_are_breakeven_unless_the_user_says_otherwise() {
        let mut journal = with_plan();
        // under 0.1% of a 1000 balance
        journal.merge(vec![trade("a", 0.5, 10)]);
        assert_eq!(journal.entries[0].kind(), Kind::Breakeven);
        journal.entries[0].breakeven = Some(false);
        assert_eq!(journal.entries[0].kind(), Kind::Win);
    }

    #[test]
    fn deleted_trades_stay_deleted() {
        let mut journal = Journal::default();
        journal.merge(vec![trade("a", 1.0, 1)]);
        journal.delete(&["bybit:a".to_string()]);
        assert_eq!(journal.merge(vec![trade("a", 1.0, 1)]), 0);
        assert!(journal.entries.is_empty());
    }

    #[test]
    fn saves_and_never_overwrites_a_damaged_file() {
        let path = std::env::temp_dir().join(format!("p2-journal-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut journal = Journal::load(&path).unwrap();
        journal.merge(vec![trade("a", 1.0, 1)]);
        journal.save(&path).unwrap();
        assert_eq!(Journal::load(&path).unwrap().entries.len(), 1);
        std::fs::write(&path, b"{broken").unwrap();
        assert!(Journal::load(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn reads_an_okx_position() {
        let e = okx_trade(
            &json!({"posId": "1", "uTime": "7", "instId": "BTC-USDT-SWAP",
            "direction": "short", "openAvgPx": "2", "closeAvgPx": "1", "realizedPnl": "3.5"}),
        );
        assert!(!e.long);
        assert_eq!((e.pnl, e.closed_at, e.fees), (3.5, 7, None));
    }
}
