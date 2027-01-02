//! Position calculator pane: sizes a trade and, after a review step, places it
//! on Bybit demo trading.

use crate::style;
use crate::widget::motion::{self, Behind, mark};
use data::panel::calculator::Config;
use iced::{
    Alignment, Border, Element, Length, Task, Theme,
    widget::{button, column, container, pick_list, row, scrollable, space, text, text_input},
};
use logilator_core::{Fees, Preview, Side, SizingError, Trade, liquidation_estimate, preview};
use logilator_trade::journal::{self, PlannedRisk};
use logilator_trade::{Client, Keys, Placed, Request, Review, Venue, keys};

/// Same safety buffer as Logilator's order step, in percent.
const LIQ_BUFFER_PCT: f64 = logilator_trade::LIQ_BUFFER_PCT;

#[derive(Debug, Clone, Copy)]
pub enum Field {
    Balance,
    RiskPct,
    Entry,
    StopLoss,
    TakeProfit,
}

/// Typed text that must never show up in a log.
#[derive(Clone, Default)]
pub struct Hidden(String);

impl Hidden {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    pub fn text(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Hidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hidden")
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    SideSelected(bool),
    Edited(Field, String),
    ChartSelected(String),
    KeyTyped(Hidden),
    SecretTyped(Hidden),
    PassphraseTyped(Hidden),
    Connect,
    Connected(Result<(), String>),
    Disconnect,
    AskReview,
    Reviewed(Box<Result<Review, String>>),
    CancelReview,
    Place,
    Placed(Result<Placed, String>),
}

const LINES_OFF: &str = "Off";

/// Network work the pane asks the dashboard to run.
#[derive(Debug, Clone)]
pub enum Job {
    Connect(Venue, Keys),
    Review(Request),
    Place(Box<Review>),
}

impl Job {
    pub fn run(self) -> Task<Message> {
        match self {
            Job::Connect(venue, typed) => Task::perform(
                async move {
                    Client::demo(venue, typed.clone()).check_keys().await?;
                    keys::save(venue, &typed)
                },
                Message::Connected,
            ),
            Job::Review(request) => Task::perform(
                async move { client(request.venue)?.review(request).await },
                |r| Message::Reviewed(Box::new(r)),
            ),
            Job::Place(review) => Task::perform(
                async move {
                    let request = review.request.clone();
                    let plan = review.plan.clone();
                    let placed = client(request.venue)?.place(*review).await?;
                    remember(&request, &plan);
                    Ok(placed)
                },
                Message::Placed,
            ),
        }
    }
}

/// Keeps the plan so the journal can compare the result with it.
fn remember(request: &Request, plan: &logilator_core::Plan) {
    let number = |text: &str| text.parse::<f64>().unwrap_or_default();
    let planned = PlannedRisk {
        venue: request.venue.name().to_string(),
        symbol: request.symbol.clone(),
        long: !request.short,
        entry: number(&plan.entry),
        stop_loss: number(&plan.stop_loss),
        take_profit: number(&plan.take_profit),
        qty: number(&plan.qty),
        leverage: plan.leverage,
        risk: plan.risk.abs(),
        risk_pct: request.risk_pct,
        balance: request.balance,
        net_profit: plan.net_profit,
        loss_with_fees: plan.loss_with_fees,
        placed_at: chrono::Utc::now().timestamp_millis(),
    };
    if planned.entry <= 0.0 {
        return;
    }
    let path = crate::screen::journal::path();
    let added = journal::update(&path, |j| {
        j.plans.push(planned);
        let extra = j.plans.len().saturating_sub(3000);
        j.plans.drain(..extra);
    });
    if let Err(e) = added {
        log::warn!("Planned risk not recorded: {e}");
    }
}

#[derive(Debug, Default)]
enum Order {
    #[default]
    Idle,
    Busy(&'static str),
    Review(Box<Review>),
    Done(String),
    Failed(String),
}

#[derive(Debug)]
pub struct Calculator {
    pub config: Config,
    connected: bool,
    key: Hidden,
    secret: Hidden,
    passphrase: Hidden,
    order: Order,
}

impl Default for Calculator {
    fn default() -> Self {
        Self::new(Config::default())
    }
}

#[derive(Debug)]
struct Sizing {
    preview: Preview,
    risk_amount: f64,
    liquidation: f64,
    liquidation_before_stop: bool,
}

/// The rates of the chosen chart's exchange.
fn fees(config: &Config) -> (&'static str, Fees) {
    Fees::for_exchange(config.chart.split_once(':').map_or("", |(e, _)| e))
}

/// `Ok(None)` while the form is incomplete.
fn size(config: &Config) -> Result<Option<Sizing>, &'static str> {
    let fields = [
        &config.balance,
        &config.risk_pct,
        &config.entry,
        &config.stop_loss,
        &config.take_profit,
    ];
    if fields.iter().any(|f| f.trim().is_empty()) {
        return Ok(None);
    }
    let parse = |text: &str| {
        text.trim()
            .parse::<f64>()
            .map_err(|_| "Use numbers only, with a dot for decimals.")
    };
    let balance = parse(&config.balance)?;
    let risk_pct = parse(&config.risk_pct)?;
    let trade = Trade {
        side: if config.short {
            Side::Short
        } else {
            Side::Long
        },
        balance,
        risk_amount: balance * risk_pct / 100.0,
        entry: parse(&config.entry)?,
        stop_loss: parse(&config.stop_loss)?,
        take_profit: parse(&config.take_profit)?,
    };
    let (_, fees) = fees(config);
    let result = preview(&trade, fees).map_err(|e| match e {
        SizingError::RiskExceedsBalance => "Risk cannot be more than 100% of the balance.",
        SizingError::WrongSide if config.short => {
            "Short: stop loss goes above entry, take profit below."
        }
        SizingError::WrongSide => "Long: stop loss goes below entry, take profit above.",
        _ => "All values must be greater than zero.",
    })?;
    let liquidation =
        liquidation_estimate(trade.side, trade.entry, result.leverage, LIQ_BUFFER_PCT);
    let liquidation_before_stop = match trade.side {
        Side::Long => liquidation >= trade.stop_loss,
        Side::Short => liquidation <= trade.stop_loss,
    };
    Ok(Some(Sizing {
        preview: result,
        risk_amount: trade.risk_amount,
        liquidation,
        liquidation_before_stop,
    }))
}

/// The tradable market behind the chosen chart.
fn market(config: &Config) -> Option<(Venue, &str)> {
    let (exchange, symbol) = config.chart.split_once(':')?;
    match exchange {
        "BybitLinear" if symbol.ends_with("USDT") => Some((Venue::Bybit, symbol)),
        "OKXLinear" if symbol.ends_with("-USDT-SWAP") => Some((Venue::Okx, symbol)),
        _ => None,
    }
}

/// The exchange the key form is for: the chart's, or Bybit.
fn venue(config: &Config) -> Venue {
    market(config).map_or(Venue::Bybit, |(venue, _)| venue)
}

/// The order described by the form, if it is complete and valid.
fn request(config: &Config) -> Option<Request> {
    size(config).ok().flatten()?;
    let parse = |text: &String| text.trim().parse::<f64>().ok();
    let (venue, symbol) = market(config)?;
    Some(Request {
        venue,
        symbol: symbol.to_string(),
        short: config.short,
        balance: parse(&config.balance)?,
        risk_pct: parse(&config.risk_pct)?,
        entry: parse(&config.entry)?,
        stop_loss: parse(&config.stop_loss)?,
        take_profit: parse(&config.take_profit)?,
    })
}

fn client(venue: Venue) -> Result<Client, String> {
    keys::load(venue)
        .map(|k| Client::demo(venue, k))
        .ok_or_else(|| format!("Connect your {} demo key first.", venue.name()))
}

fn price(value: f64) -> String {
    if value.abs() >= 100.0 {
        format!("{value:.2}")
    } else {
        format!("{value:.6}")
    }
}

impl Calculator {
    pub fn new(config: Config) -> Self {
        Self {
            connected: keys::load(venue(&config)).is_some(),
            config,
            key: Hidden::default(),
            secret: Hidden::default(),
            passphrase: Hidden::default(),
            order: Order::Idle,
        }
    }

    /// Returns the network work to run, if any.
    pub fn update(&mut self, message: Message) -> Option<Job> {
        let busy = matches!(self.order, Order::Busy(_));
        match message {
            // The form is locked while a request is out.
            Message::SideSelected(_)
            | Message::ChartSelected(_)
            | Message::Edited(..)
            | Message::Connect
            | Message::Disconnect
            | Message::AskReview
                if busy => {}
            Message::SideSelected(short) => {
                self.config.short = short;
                self.order = Order::Idle;
            }
            Message::ChartSelected(chart) => {
                let before = venue(&self.config);
                self.config.chart = if chart == LINES_OFF {
                    String::new()
                } else {
                    chart
                };
                let after = venue(&self.config);
                if after != before {
                    // Never carry typed secrets over to another exchange.
                    self.key = Hidden::default();
                    self.secret = Hidden::default();
                    self.passphrase = Hidden::default();
                    self.connected = keys::load(after).is_some();
                }
                self.order = Order::Idle;
            }
            Message::Edited(field, value) => {
                if value.len() > 20 {
                    return None;
                }
                let target = match field {
                    Field::Balance => &mut self.config.balance,
                    Field::RiskPct => &mut self.config.risk_pct,
                    Field::Entry => &mut self.config.entry,
                    Field::StopLoss => &mut self.config.stop_loss,
                    Field::TakeProfit => &mut self.config.take_profit,
                };
                *target = value;
                self.order = Order::Idle;
            }
            Message::KeyTyped(key) => self.key = key,
            Message::SecretTyped(secret) => self.secret = secret,
            Message::PassphraseTyped(passphrase) => self.passphrase = passphrase,
            Message::Connect => {
                let venue = venue(&self.config);
                let typed = Keys {
                    key: self.key.0.trim().to_string(),
                    secret: self.secret.0.trim().to_string(),
                    passphrase: self.passphrase.0.clone(),
                };
                if typed.key.is_empty()
                    || typed.secret.is_empty()
                    || (venue == Venue::Okx && typed.passphrase.is_empty())
                {
                    self.order = Order::Failed("Fill in every key field.".into());
                    return None;
                }
                self.order = Order::Busy("Checking the key...");
                return Some(Job::Connect(venue, typed));
            }
            Message::Connected(result) => match result {
                Ok(()) => {
                    self.connected = true;
                    self.key = Hidden::default();
                    self.secret = Hidden::default();
                    self.passphrase = Hidden::default();
                    self.order = Order::Idle;
                }
                Err(e) => self.order = Order::Failed(e),
            },
            Message::Disconnect => match keys::delete(venue(&self.config)) {
                Ok(()) => {
                    self.connected = false;
                    self.order = Order::Idle;
                }
                Err(e) => self.order = Order::Failed(e),
            },
            Message::AskReview => {
                let request = request(&self.config)?;
                self.order = Order::Busy("Checking your demo account...");
                return Some(Job::Review(request));
            }
            Message::Reviewed(result) => {
                self.order = match *result {
                    Ok(review) => Order::Review(Box::new(review)),
                    Err(e) => Order::Failed(e),
                };
            }
            Message::CancelReview => {
                if !busy {
                    self.order = Order::Idle;
                }
            }
            Message::Place => {
                // Taking the review out means one click can send only once.
                match std::mem::replace(&mut self.order, Order::Busy("Sending the order...")) {
                    Order::Review(review) => {
                        return Some(Job::Place(review));
                    }
                    other => self.order = other,
                }
            }
            Message::Placed(result) => {
                self.order = match result {
                    Ok(placed) => Order::Done(format!("Demo order placed. ID {}", placed.order_id)),
                    Err(e) => Order::Failed(e),
                };
            }
        }
        None
    }

    pub fn view(&self, charts: &[String]) -> Element<'_, Message> {
        let input = |label: &'static str, value: &str, field| {
            column![
                muted(label),
                text_input("0", value)
                    .padding(8)
                    .on_input(move |v| Message::Edited(field, v)),
            ]
            .spacing(3)
            .width(Length::Fill)
        };

        let header = row![
            mark(34),
            column![
                text("LOGILATOR").size(style::text_size::TITLE),
                muted("Position calculator"),
            ],
            space::horizontal(),
            container(text("DEMO").size(style::text_size::SMALL))
                .padding([2, 8])
                .style(chip),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut options = vec![LINES_OFF.to_string()];
        options.extend_from_slice(charts);
        let selected = if self.config.chart.is_empty() {
            LINES_OFF.to_string()
        } else {
            self.config.chart.clone()
        };

        let trade = column![
            motion::side_switch(self.config.short, Message::SideSelected),
            row![
                input("Balance (USDT)", &self.config.balance, Field::Balance),
                input("Risk (%)", &self.config.risk_pct, Field::RiskPct),
            ]
            .spacing(8),
            input("Entry", &self.config.entry, Field::Entry),
            row![
                input("Stop loss", &self.config.stop_loss, Field::StopLoss),
                input("Take profit", &self.config.take_profit, Field::TakeProfit),
            ]
            .spacing(8),
            column![
                muted("Chart (lines and orders)"),
                pick_list(options, Some(selected), Message::ChartSelected).width(Length::Fill),
            ]
            .spacing(3),
        ]
        .spacing(8);

        let mut page = column![header, card(trade)]
            .spacing(10)
            .padding(12)
            .max_width(420);

        match size(&self.config) {
            Ok(None) => page = page.push(muted("Fill in every field to size the trade.")),
            Err(message) => page = page.push(text(message).style(text::danger)),
            Ok(Some(s)) => {
                page = page.push(motion::reveal(
                    self.results(s),
                    motion::key("results"),
                    0.0,
                    Behind::Card,
                ));
            }
        }
        page = page.push(self.order_section());

        scrollable(container(page).center_x(Length::Fill))
            .height(Length::Fill)
            .into()
    }

    fn results(&self, s: Sizing) -> Element<'_, Message> {
        let p = &s.preview;
        let headline = column![
            muted("Position size"),
            motion::counter(p.qty, 6),
            muted_owned(format!(
                "{:.2} USDT  |  {:.0}x leverage",
                p.notional, p.leverage
            )),
        ]
        .spacing(2);

        let mut body = column![
            headline,
            motion::ratio(p.risk_reward),
            line("Reward : risk", format!("{:.2}", p.risk_reward)),
            line("Risk", format!("{:.2} USDT", s.risk_amount)),
            line("Net profit at target", format!("{:.2} USDT", p.net_profit)),
            line("Net loss at stop", format!("-{:.2} USDT", p.net_loss)),
            line(
                "Margin + fee reserve",
                format!("{:.2} USDT", p.margin + p.fee_reserve)
            ),
            line("Est. liquidation", price(s.liquidation)),
        ]
        .spacing(6);

        if s.liquidation_before_stop {
            body = body.push(
                text("WARNING: liquidation may hit before your stop loss.").style(text::danger),
            );
        }
        if p.margin + p.fee_reserve > self.config.balance.trim().parse().unwrap_or(0.0) {
            body = body.push(
                text("Margin and fees exceed the balance. Lower the risk.").style(text::danger),
            );
        }
        let (exchange, rates) = fees(&self.config);
        let percent = |rate: f64| format!("{}%", (rate * 1e5).round() / 1e3);
        body = body.push(muted_owned(format!(
            "{exchange} fees: maker {}, taker {}. Base tier; yours may differ.",
            percent(rates.maker),
            percent(rates.taker)
        )));
        card(body.push(muted("Estimate, before exchange rounding.")))
    }

    fn order_section(&self) -> Element<'_, Message> {
        let venue = venue(&self.config);
        let mut body = column![text(format!("{} demo order", venue.name()))].spacing(8);

        if !self.connected {
            body = body
                .push(muted(
                    "Make a key inside the exchange's demo trading, without withdrawal \
                     permission. It is stored in your system keychain.",
                ))
                .push(
                    text_input("API key", &self.key.0)
                        .padding(8)
                        .on_input(|v| Message::KeyTyped(Hidden(v))),
                )
                .push(
                    text_input("API secret", &self.secret.0)
                        .secure(true)
                        .padding(8)
                        .on_input(|v| Message::SecretTyped(Hidden(v))),
                );
            if venue == Venue::Okx {
                body = body.push(
                    text_input("API passphrase", &self.passphrase.0)
                        .secure(true)
                        .padding(8)
                        .on_input(|v| Message::PassphraseTyped(Hidden(v))),
                );
            }
            body = body.push(wide("Connect", button::primary, Some(Message::Connect)));
        }

        match &self.order {
            Order::Busy(what) => body = body.push(muted(what)),
            Order::Failed(e) => body = body.push(text(e).style(text::danger)),
            Order::Done(message) => body = body.push(text(message).style(text::success)),
            Order::Idle | Order::Review(_) => {}
        }

        if let Order::Review(review) = &self.order {
            let plan = &review.plan;
            let side = if review.request.short { "SELL" } else { "BUY" };
            body = body
                .push(text(format!("{side} {} {}", plan.qty, review.request.symbol)).size(18))
                .push(muted_owned(review.contracts.clone().unwrap_or_default()))
                .push(line("Limit price", plan.entry.clone()))
                .push(line("Stop loss (market)", plan.stop_loss.clone()))
                .push(line("Take profit (limit)", plan.take_profit.clone()))
                .push(line("Leverage", format!("{:.0}x", plan.leverage)))
                .push(line(
                    "Loss at stop with fees",
                    format!("{:.2} USDT", plan.loss_with_fees),
                ));
            for warning in &review.warnings {
                body = body.push(muted(warning));
            }
            body = body.push(
                row![
                    wide("Cancel", button::secondary, Some(Message::CancelReview)),
                    wide(
                        "Place order",
                        if review.request.short {
                            button::danger
                        } else {
                            button::success
                        },
                        Some(Message::Place)
                    ),
                ]
                .spacing(6),
            );
        } else if self.connected {
            if let Some((_, symbol)) = market(&self.config) {
                let ready =
                    request(&self.config).is_some() && !matches!(self.order, Order::Busy(_));
                body = body.push(
                    button(
                        text(format!("Review {symbol} order"))
                            .width(Length::Fill)
                            .center(),
                    )
                    .width(Length::Fill)
                    .padding(8)
                    .on_press_maybe(ready.then_some(Message::AskReview)),
                );
            } else {
                body = body.push(muted(
                    "Pick a Bybit or OKX USDT perpetual chart above to trade it.",
                ));
            }
        }

        if self.connected {
            body = body.push(
                button(text("Disconnect key").size(style::text_size::SMALL))
                    .style(button::text)
                    .padding(0)
                    .on_press(Message::Disconnect),
            );
        }
        card(body)
    }
}

fn muted<'a>(content: &'a str) -> iced::widget::Text<'a> {
    text(content)
        .size(style::text_size::SMALL)
        .style(|t: &Theme| text::Style {
            color: Some(t.palette().text.scale_alpha(0.6)),
        })
}

fn muted_owned<'a>(content: String) -> iced::widget::Text<'a> {
    text(content)
        .size(style::text_size::SMALL)
        .style(|t: &Theme| text::Style {
            color: Some(t.palette().text.scale_alpha(0.6)),
        })
}

fn line<'a>(label: &'a str, value: String) -> Element<'a, Message> {
    row![muted(label).width(Length::Fill), text(value)]
        .spacing(8)
        .into()
}

fn wide<'a>(
    label: &'a str,
    style: fn(&Theme, button::Status) -> button::Style,
    press: Option<Message>,
) -> Element<'a, Message> {
    button(text(label).width(Length::Fill).center())
        .width(Length::Fill)
        .padding(8)
        .style(style)
        .on_press_maybe(press)
        .into()
}

fn chip(theme: &Theme) -> container::Style {
    container::Style {
        border: Border {
            width: 1.0,
            radius: 20.0.into(),
            color: theme.palette().text.scale_alpha(0.35),
        },
        ..container::Style::default()
    }
}

fn card<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding(12)
        .width(Length::Fill)
        .style(|t: &Theme| container::Style {
            background: Some(t.extended_palette().background.weakest.color.into()),
            border: Border {
                width: 1.0,
                radius: 10.0.into(),
                color: t.palette().text.scale_alpha(0.10),
            },
            ..container::Style::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled() -> Config {
        Config {
            short: false,
            balance: "1000".into(),
            risk_pct: "1".into(),
            entry: "100".into(),
            stop_loss: "99".into(),
            take_profit: "102".into(),
            chart: String::new(),
        }
    }

    #[test]
    fn sizes_a_long() {
        let s = size(&filled()).unwrap().unwrap();
        assert!((s.preview.qty - 10.0).abs() < 1e-9);
        assert!((s.risk_amount - 10.0).abs() < 1e-9);
        assert!(!s.liquidation_before_stop);
    }

    #[test]
    fn warns_with_the_buffer() {
        // 50% risk with a 0.5% stop needs 100x: inside the buffer.
        let config = Config {
            risk_pct: "50".into(),
            stop_loss: "99.5".into(),
            balance: "1000".into(),
            ..filled()
        };
        let s = size(&config).unwrap().unwrap();
        assert!(s.liquidation_before_stop);
    }

    #[test]
    fn incomplete_and_invalid_forms() {
        assert!(size(&Config::default()).unwrap().is_none());
        for bad in ["abc", "nan", "inf", "-5", "0"] {
            let config = Config {
                entry: bad.into(),
                ..filled()
            };
            assert!(size(&config).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_supported_charts_can_trade() {
        let mut config = filled();
        assert!(request(&config).is_none());
        config.chart = "BinanceLinear:BTCUSDT".into();
        assert!(request(&config).is_none());
        config.chart = "BybitLinear:BTCUSDT".into();
        assert_eq!(request(&config).unwrap().symbol, "BTCUSDT");
        config.chart = "OKXLinear:BTC-USDT-SWAP".into();
        assert_eq!(request(&config).unwrap().venue, Venue::Okx);
    }

    #[test]
    fn nothing_is_sent_without_a_review() {
        let mut pane = Calculator::new(filled());
        assert!(pane.update(Message::Place).is_none());
    }

    #[test]
    fn typed_secrets_stay_out_of_logs() {
        let message = Message::SecretTyped(Hidden("topsecret".into()));
        assert!(!format!("{message:?}").contains("topsecret"));
    }

    /// The names must match what the charts themselves report.
    #[test]
    fn real_chart_names_are_recognised() {
        use exchange::{Ticker, adapter::Exchange};
        for (symbol, exchange, venue) in [
            ("BTCUSDT", Exchange::BybitLinear, Venue::Bybit),
            ("BTC-USDT-SWAP", Exchange::OkexLinear, Venue::Okx),
        ] {
            let mut config = filled();
            config.chart = Ticker::new(symbol, exchange).symbol_and_exchange_string();
            assert_eq!(market(&config), Some((venue, symbol)), "{}", config.chart);
        }
    }
}
