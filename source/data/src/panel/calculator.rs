use serde::{Deserialize, Serialize};

/// What the user typed into a calculator pane, kept as text so that a
/// half-typed number survives a restart.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub short: bool,
    pub balance: String,
    pub risk_pct: String,
    pub entry: String,
    pub stop_loss: String,
    pub take_profit: String,
    /// Candlestick chart that shows the lines, as `Exchange:SYMBOL`. Empty is off.
    pub chart: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            short: false,
            balance: String::new(),
            risk_pct: "1".to_string(),
            entry: String::new(),
            stop_loss: String::new(),
            take_profit: String::new(),
            chart: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Entry,
    StopLoss,
    TakeProfit,
}

impl LineKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Entry => "Entry",
            Self::StopLoss => "Stop",
            Self::TakeProfit => "Target",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PriceLine {
    pub kind: LineKind,
    pub price: f32,
    /// The text as typed, so the label never shows rounding noise.
    pub text: String,
}

impl Config {
    /// The lines this calculator asks `chart` to show. Unfinished or
    /// invalid fields are left out.
    pub fn lines_for(&self, chart: &str) -> Vec<PriceLine> {
        if self.chart.is_empty() || self.chart != chart {
            return Vec::new();
        }
        [
            (LineKind::Entry, &self.entry),
            (LineKind::StopLoss, &self.stop_loss),
            (LineKind::TakeProfit, &self.take_profit),
        ]
        .into_iter()
        .filter_map(|(kind, text)| {
            let text = text.trim();
            let price = text.parse::<f32>().ok()?;
            (price.is_finite() && price > 0.0).then(|| PriceLine {
                kind,
                price,
                text: text.to_string(),
            })
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Config;
    use crate::layout::pane::Pane;

    #[test]
    fn lines_only_on_the_chosen_chart() {
        let config = Config {
            chart: "BybitLinear:BTCUSDT".into(),
            entry: "97000".into(),
            stop_loss: "abc".into(),
            take_profit: "99000".into(),
            ..Config::default()
        };
        assert_eq!(config.lines_for("BybitLinear:BTCUSDT").len(), 2);
        assert!(config.lines_for("BybitLinear:ETHUSDT").is_empty());
        assert!(Config::default().lines_for("").is_empty());
    }

    #[test]
    fn a_saved_calculator_pane_loads_again() {
        let config = Config {
            short: true,
            balance: "1000".into(),
            entry: "100.".into(),
            ..Config::default()
        };
        let pane = Pane::Calculator {
            config: config.clone(),
            link_group: None,
        };
        let json = serde_json::to_string(&pane).unwrap();
        match serde_json::from_str::<Pane>(&json).unwrap() {
            Pane::Calculator { config: loaded, .. } => assert_eq!(loaded, config),
            other => panic!("wrong pane: {other:?}"),
        }
    }
}
