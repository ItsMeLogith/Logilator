//! Journal page, laid out like the web Logilator's: results on top, the trade
//! list with filters, and one trade's details beside it.

use super::page::{card, card_style, muted};
use crate::style;
use crate::widget::motion::{self, Behind};
use iced::{
    Alignment, Border, Element, Length, Task, Theme,
    widget::{
        button, checkbox, column, container, pick_list, row, rule, scrollable, space, text,
        text_editor, text_input,
    },
};
use logilator_trade::journal::{self, Entry, Journal, Kind};
use logilator_trade::{Client, Venue, keys};
use std::collections::HashSet;
use std::path::PathBuf;

/// Rows drawn at once; the figures still cover every trade.
const ROWS: usize = 300;
const ALL_SYMBOLS: &str = "All symbols";
const RESULTS: [&str; 4] = ["All results", "Wins", "Losses", "Breakeven"];
const SIDES: [&str; 3] = ["Long and short", "Long", "Short"];

pub fn path() -> PathBuf {
    data::data_path(Some("journal.json"))
}

#[derive(Debug, Clone)]
pub enum Message {
    Sync,
    Synced(Vec<Entry>, Vec<String>),
    Export,
    ToggleChart,
    Search(String),
    Symbol(String),
    Result(&'static str),
    Side(&'static str),
    Check(String, bool),
    CheckAll(bool),
    Select(String),
    Breakeven(String, Option<bool>),
    Rate(u8),
    TagTyped(String),
    AddTag,
    RemoveTag(String),
    Note(text_editor::Action),
    AskDelete(Vec<String>),
    ConfirmDelete,
    CancelDelete,
}

pub struct Page {
    journal: Journal,
    syncing: bool,
    status: String,
    chart: bool,
    search: String,
    symbol: String,
    result: &'static str,
    side: &'static str,
    checked: HashSet<String>,
    selected: Option<String>,
    note: text_editor::Content,
    tag: String,
    pending_delete: Vec<String>,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            journal: Journal::default(),
            syncing: false,
            status: String::new(),
            chart: false,
            search: String::new(),
            symbol: ALL_SYMBOLS.to_string(),
            result: RESULTS[0],
            side: SIDES[0],
            checked: HashSet::new(),
            selected: None,
            note: text_editor::Content::new(),
            tag: String::new(),
            pending_delete: Vec::new(),
        }
    }
}

async fn fetch() -> (Vec<Entry>, Vec<String>) {
    let mut trades = Vec::new();
    let mut problems = Vec::new();
    let mut connected = false;
    for venue in [Venue::Bybit, Venue::Okx] {
        let Some(keys) = keys::load(venue) else {
            continue;
        };
        connected = true;
        match Client::demo(venue, keys).closed_trades().await {
            Ok(mut found) => trades.append(&mut found),
            Err(e) => problems.push(format!("{}: {e}", venue.name())),
        }
    }
    if !connected {
        problems.push("Connect a demo key in the Calculator on Main first.".into());
    }
    (trades, problems)
}

fn date(millis: i64) -> String {
    chrono::DateTime::from_timestamp_millis(millis)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%d %b %Y, %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn number(value: f64) -> String {
    let text = format!("{value:.6}");
    let short = text.trim_end_matches('0').trim_end_matches('.');
    short.to_string()
}

fn optional(value: Option<f64>, f: impl Fn(f64) -> String) -> String {
    value.map_or_else(|| "-".to_string(), f)
}

type Tone = fn(&Theme) -> text::Style;

fn tone(value: f64) -> Tone {
    if value > 0.0 {
        text::success
    } else if value < 0.0 {
        text::danger
    } else {
        text::default
    }
}

fn faded(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(theme.palette().text.scale_alpha(0.6)),
    }
}

fn kind_tone(kind: Kind) -> Tone {
    match kind {
        Kind::Win => text::success,
        Kind::Loss => text::danger,
        Kind::Breakeven => faded,
    }
}

fn result_name(e: &Entry) -> &'static str {
    match e.kind() {
        Kind::Breakeven => "Breakeven",
        Kind::Win => e.exit_reason().unwrap_or("Win"),
        Kind::Loss => e.exit_reason().unwrap_or("Loss"),
    }
}

/// Spreadsheet cell, made safe against formulas.
fn cell(value: &str) -> String {
    let guard =
        if value.starts_with(['=', '+', '-', '@', '\t', '\r']) && value.parse::<f64>().is_err() {
            "'"
        } else {
            ""
        };
    format!("\"{guard}{}\"", value.replace('"', "\"\""))
}

fn csv(list: &[&Entry]) -> String {
    let mut out = String::from(
        "closed,venue,symbol,direction,qty,entry,exit,pnl,fees,result,exit_reason,r_multiple,\
         planned_sl,planned_tp,planned_risk,leverage,rating,tags,notes\n",
    );
    for e in list {
        let plan = e.plan.as_ref();
        let fields = [
            date(e.closed_at),
            e.venue.clone(),
            e.symbol.clone(),
            if e.long { "long" } else { "short" }.to_string(),
            number(e.qty),
            number(e.entry),
            number(e.exit),
            number(e.pnl),
            e.fees.map(number).unwrap_or_default(),
            format!("{:?}", e.kind()).to_lowercase(),
            e.exit_reason().unwrap_or_default().to_string(),
            e.r_multiple().map(number).unwrap_or_default(),
            plan.map(|p| number(p.stop_loss)).unwrap_or_default(),
            plan.map(|p| number(p.take_profit)).unwrap_or_default(),
            plan.map(|p| number(p.risk)).unwrap_or_default(),
            number(e.leverage),
            e.rating.to_string(),
            e.tags.join("; "),
            e.note.clone(),
        ];
        let line: Vec<String> = fields.iter().map(|f| cell(f)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}

/// The Downloads folder when there is one, else the app's data folder.
fn export_path(name: &str) -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(|home| PathBuf::from(home).join("Downloads"))
        .filter(|folder| folder.is_dir())
        .map_or_else(|| data::data_path(Some(name)), |folder| folder.join(name))
}

fn ghost(theme: &Theme, status: button::Status) -> button::Style {
    let text = theme.palette().text;
    button::Style {
        background: Some(
            text.scale_alpha(if status == button::Status::Hovered {
                0.14
            } else {
                0.07
            })
            .into(),
        ),
        text_color: text.scale_alpha(if status == button::Status::Disabled {
            0.35
        } else {
            1.0
        }),
        border: Border {
            width: 1.0,
            radius: 7.0.into(),
            color: text.scale_alpha(0.16),
        },
        ..button::Style::default()
    }
}

fn danger_ghost(theme: &Theme, status: button::Status) -> button::Style {
    let mut style = ghost(theme, status);
    let alpha = if status == button::Status::Disabled {
        0.35
    } else {
        1.0
    };
    style.text_color = theme.palette().danger.scale_alpha(alpha);
    style.border.color = theme.palette().danger.scale_alpha(0.45 * alpha);
    style
}

fn action<'a>(label: impl text::IntoFragment<'a>) -> button::Button<'a, Message> {
    button(text(label).size(style::text_size::SMALL))
        .padding([6, 12])
        .style(ghost)
}

fn section(title: &'static str) -> Element<'static, Message> {
    column![muted(title), rule::horizontal(1).style(style::split_ruler)]
        .spacing(4)
        .padding([8, 0])
        .into()
}

fn pair<'a>(label: &'a str, value: String) -> Element<'a, Message> {
    row![muted(label).width(Length::Fill), text(value)]
        .spacing(10)
        .into()
}

impl Page {
    /// Reads the file again, then syncs so new trades appear by themselves.
    pub fn open(&mut self) -> Task<Message> {
        match Journal::load(&path()) {
            Ok(journal) => self.journal = journal,
            Err(e) => {
                self.status = e;
                return Task::none();
            }
        }
        if keys::load(Venue::Bybit).is_none() && keys::load(Venue::Okx).is_none() {
            return Task::none();
        }
        self.update(Message::Sync)
    }

    fn change(&mut self, change: impl FnOnce(&mut Journal)) -> bool {
        match journal::update(&path(), change) {
            Ok(journal) => {
                self.journal = journal;
                true
            }
            Err(e) => {
                self.status = e;
                false
            }
        }
    }

    fn edit(&mut self, id: &str, change: impl FnOnce(&mut Entry)) {
        let id = id.to_string();
        self.change(|j| {
            if let Some(e) = j.entries.iter_mut().find(|e| e.id == id) {
                change(e);
            }
        });
    }

    fn entry(&self) -> Option<&Entry> {
        let id = self.selected.as_ref()?;
        self.journal.entries.iter().find(|e| &e.id == id)
    }

    fn filtered(&self) -> Vec<&Entry> {
        let query = self.search.trim().to_lowercase();
        self.journal
            .entries
            .iter()
            .filter(|e| self.symbol == ALL_SYMBOLS || e.symbol == self.symbol)
            .filter(|e| match self.result {
                "Wins" => e.kind() == Kind::Win,
                "Losses" => e.kind() == Kind::Loss,
                "Breakeven" => e.kind() == Kind::Breakeven,
                _ => true,
            })
            .filter(|e| match self.side {
                "Long" => e.long,
                "Short" => !e.long,
                _ => true,
            })
            .filter(|e| {
                query.is_empty()
                    || format!(
                        "{} {} {} {}",
                        e.symbol,
                        e.note,
                        e.tags.join(" "),
                        e.exit_reason().unwrap_or_default()
                    )
                    .to_lowercase()
                    .contains(&query)
            })
            .collect()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Sync => {
                if !self.syncing {
                    self.syncing = true;
                    self.status = "Syncing...".into();
                    return Task::perform(fetch(), |(t, p)| Message::Synced(t, p));
                }
            }
            Message::Synced(trades, problems) => {
                self.syncing = false;
                let mut added = 0;
                if self.change(|j| added = j.merge(trades)) {
                    self.status = if problems.is_empty() {
                        let now = chrono::Local::now().format("%H:%M");
                        match added {
                            0 => format!("Synced {now}"),
                            n => format!("Synced {now}, {n} new"),
                        }
                    } else {
                        problems.join(" ")
                    };
                }
            }
            Message::Export => {
                let name = format!("journal-{}.csv", chrono::Local::now().format("%Y-%m-%d"));
                let file = export_path(&name);
                self.status = match std::fs::write(&file, csv(&self.filtered())) {
                    Ok(()) => format!("Saved {}", file.display()),
                    Err(e) => format!("Could not export: {e}"),
                };
            }
            Message::ToggleChart => self.chart = !self.chart,
            Message::Search(search) => self.search = search,
            Message::Symbol(symbol) => self.symbol = symbol,
            Message::Result(result) => self.result = result,
            Message::Side(side) => self.side = side,
            Message::Check(id, on) => {
                if on {
                    self.checked.insert(id);
                } else {
                    self.checked.remove(&id);
                }
            }
            Message::CheckAll(on) => {
                let shown: Vec<String> = self.filtered().iter().map(|e| e.id.clone()).collect();
                for id in shown {
                    if on {
                        self.checked.insert(id);
                    } else {
                        self.checked.remove(&id);
                    }
                }
            }
            Message::Select(id) => {
                self.selected = Some(id);
                self.tag.clear();
                let note = self.entry().map(|e| e.note.clone()).unwrap_or_default();
                self.note = text_editor::Content::with_text(&note);
            }
            Message::Breakeven(id, value) => self.edit(&id, |e| e.breakeven = value),
            Message::Rate(stars) => {
                if let Some(id) = self.selected.clone() {
                    // the same star again clears the rating
                    self.edit(&id, |e| {
                        e.rating = if e.rating == stars { 0 } else { stars }
                    });
                }
            }
            Message::TagTyped(tag) => {
                if tag.chars().count() <= 24 {
                    self.tag = tag;
                }
            }
            Message::AddTag => {
                let tag = self.tag.split_whitespace().collect::<Vec<_>>().join(" ");
                if let Some(id) = self.selected.clone()
                    && !tag.is_empty()
                {
                    self.tag.clear();
                    self.edit(&id, |e| {
                        if !e.tags.contains(&tag) && e.tags.len() < 10 {
                            e.tags.push(tag);
                        }
                    });
                }
            }
            Message::RemoveTag(tag) => {
                if let Some(id) = self.selected.clone() {
                    self.edit(&id, |e| e.tags.retain(|t| *t != tag));
                }
            }
            Message::Note(edit) => {
                let changes = edit.is_edit();
                self.note.perform(edit);
                if changes && let Some(id) = self.selected.clone() {
                    let note: String = self.note.text().chars().take(4000).collect();
                    self.edit(&id, |e| e.note = note.trim_end().to_string());
                }
            }
            Message::AskDelete(ids) => self.pending_delete = ids,
            Message::CancelDelete => self.pending_delete.clear(),
            Message::ConfirmDelete => {
                let ids = std::mem::take(&mut self.pending_delete);
                if self.change(|j| j.delete(&ids)) {
                    self.checked.retain(|id| !ids.contains(id));
                    if self.selected.as_ref().is_some_and(|id| ids.contains(id)) {
                        self.selected = None;
                    }
                }
            }
        }
        Task::none()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let list = self.filtered();

        let header = row![
            text("Trade Journal").size(20),
            container(text("DEMO").size(style::text_size::SMALL))
                .padding([2, 8])
                .style(card_style),
            muted(self.status.as_str()),
            space::horizontal(),
            action(if self.chart {
                "Hide chart"
            } else {
                "Profit chart"
            })
            .on_press(Message::ToggleChart),
            action("Refresh").on_press_maybe((!self.syncing).then_some(Message::Sync)),
            action("Export CSV").on_press_maybe((!list.is_empty()).then_some(Message::Export)),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let mut page = column![
            header,
            motion::reveal(
                self.summary(&list),
                motion::key("summary"),
                0.05,
                Behind::Page
            )
        ]
        .spacing(12);
        if self.chart {
            page = page.push(motion::reveal(
                card(
                    column![
                        muted("Running profit"),
                        motion::curve(journal::equity(&list))
                    ]
                    .spacing(8),
                ),
                motion::key("chart"),
                0.0,
                Behind::Page,
            ));
        }
        page = page.push(self.filters());
        if !self.pending_delete.is_empty() {
            page = page.push(card(
                row![
                    text(format!(
                        "Delete {} from your journal? Exchange records are not affected, but \
                         notes and tags are lost.",
                        match self.pending_delete.len() {
                            1 => "this entry".to_string(),
                            n => format!("{n} entries"),
                        }
                    ))
                    .width(Length::Fill),
                    action("Delete")
                        .style(danger_ghost)
                        .on_press(Message::ConfirmDelete),
                    action("Cancel").on_press(Message::CancelDelete),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ));
        }
        page = page.push(
            row![
                container(self.table(&list))
                    .width(Length::FillPortion(5))
                    .height(Length::Fill)
                    .style(card_style),
                container(self.detail())
                    .width(Length::FillPortion(3))
                    .height(Length::Fill)
                    .style(card_style),
            ]
            .spacing(12)
            .height(Length::Fill),
        );

        page.padding(16).height(Length::Fill).into()
    }

    fn summary<'a>(&'a self, list: &[&Entry]) -> Element<'a, Message> {
        let s = journal::stats(list);
        let money = |v: f64| format!("{v:+.2}");

        let total: Element<'_, Message> = if s.trades == 0 {
            text("-").size(28).into()
        } else {
            motion::figure(s.total, 2, " USDT", true)
        };
        let under = match s.profit_factor {
            Some(f) => format!("{} trades, profit factor {f:.2}", s.trades),
            None => format!("{} trades", s.trades),
        };
        // wins, breakeven and losses drawn to scale
        let part = |count: usize, color: fn(&Theme) -> iced::Color| {
            container(space::horizontal())
                .width(Length::FillPortion(count as u16))
                .height(8)
                .style(move |t: &Theme| container::Style {
                    background: Some(color(t).into()),
                    border: iced::border::rounded(4),
                    ..container::Style::default()
                })
        };
        let mut split = row![].spacing(2);
        if s.trades == 0 {
            split = split.push(part(1, |t| t.palette().text.scale_alpha(0.08)));
        }
        if s.wins > 0 {
            split = split.push(part(s.wins, |t| t.palette().success));
        }
        if s.breakeven > 0 {
            split = split.push(part(s.breakeven, |t| t.palette().text.scale_alpha(0.45)));
        }
        if s.losses > 0 {
            split = split.push(part(s.losses, |t| t.palette().danger));
        }
        let rate = |name: &'static str, count: usize, tone: Tone| {
            column![
                text(if s.trades == 0 {
                    "-".to_string()
                } else {
                    format!("{:.1}%", s.share(count))
                })
                .size(18)
                .style(tone),
                text(name).size(style::text_size::SMALL).style(tone),
                muted(format!("{count} trades")),
            ]
            .width(Length::Fill)
        };
        let hero = card(
            column![
                muted("TOTAL P&L"),
                total,
                muted(under),
                split,
                row![
                    rate("Win rate", s.wins, text::success),
                    rate("Breakeven", s.breakeven, faded),
                    rate("Loss rate", s.losses, text::danger),
                ],
            ]
            .spacing(6),
        )
        .width(Length::FillPortion(2));

        let tile = |name: &'static str, value: String, tone: Tone, note: &'static str| {
            card(column![muted(name), text(value).size(18).style(tone), muted(note),].spacing(4))
                .height(Length::Fill)
        };
        let signed = |v: Option<f64>| v.map_or(text::default as Tone, tone);
        let grid = column![
            row![
                tile(
                    "AVG LEVERAGE",
                    optional(s.average_leverage, |v| format!("{v:.1}x")),
                    text::default,
                    "all trades"
                ),
                tile(
                    "AVG RISK / TRADE",
                    optional(s.average_risk_pct, |v| format!("{v:.2}%")),
                    text::default,
                    "app trades"
                ),
                tile(
                    "AVG R:R",
                    optional(s.average_reward_to_risk, |v| format!("1 : {v:.2}")),
                    text::default,
                    "planned"
                ),
                tile(
                    "AVG GAIN / TRADE",
                    optional(s.average_gain_pct, |v| format!("{v:+.2}%")),
                    signed(s.average_gain_pct),
                    "of account"
                ),
            ]
            .spacing(8),
            row![
                tile(
                    "TOTAL FEES",
                    optional(s.fees, |v| format!("{v:.2} USDT")),
                    text::default,
                    "as reported"
                ),
                tile(
                    "AVG R",
                    optional(s.average_r, |v| format!("{v:+.2}R")),
                    signed(s.average_r),
                    "vs planned risk"
                ),
                tile(
                    "BEST TRADE",
                    optional(s.best, money),
                    signed(s.best),
                    "USDT"
                ),
                tile(
                    "WORST TRADE",
                    optional(s.worst, money),
                    signed(s.worst),
                    "USDT"
                ),
            ]
            .spacing(8),
        ]
        .spacing(8)
        .width(Length::FillPortion(5));

        row![hero, grid].spacing(12).height(180).into()
    }

    fn filters(&self) -> Element<'_, Message> {
        let mut symbols: Vec<String> = self
            .journal
            .entries
            .iter()
            .map(|e| e.symbol.clone())
            .collect();
        symbols.sort();
        symbols.dedup();
        symbols.insert(0, ALL_SYMBOLS.to_string());

        let checked: Vec<String> = self.checked.iter().cloned().collect();
        let every: Vec<String> = self.journal.entries.iter().map(|e| e.id.clone()).collect();

        row![
            text_input("Search notes, tags, symbol", &self.search)
                .on_input(Message::Search)
                .padding(7)
                .width(240),
            pick_list(symbols, Some(self.symbol.clone()), Message::Symbol),
            pick_list(RESULTS, Some(self.result), Message::Result),
            pick_list(SIDES, Some(self.side), Message::Side),
            space::horizontal(),
            action(if checked.is_empty() {
                "Delete selected".to_string()
            } else {
                format!("Delete selected ({})", checked.len())
            })
            .style(danger_ghost)
            .on_press_maybe((!checked.is_empty()).then_some(Message::AskDelete(checked))),
            action("Delete all")
                .style(danger_ghost)
                .on_press_maybe((!every.is_empty()).then_some(Message::AskDelete(every))),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }

    fn table<'a>(&'a self, list: &[&'a Entry]) -> Element<'a, Message> {
        if list.is_empty() {
            return container(muted(if self.journal.entries.is_empty() {
                "No completed trades yet. Trades you close on your demo account appear here \
                 after a sync."
            } else {
                "No trades match these filters."
            }))
            .padding(30)
            .center(Length::Fill)
            .into();
        }
        let column_width = |n| Length::FillPortion(n);
        let all = list.iter().all(|e| self.checked.contains(&e.id));
        let head = row![
            checkbox(all).on_toggle(Message::CheckAll),
            muted("CLOSED").width(column_width(5)),
            muted("SYMBOL").width(column_width(5)),
            muted("ENTRY → EXIT").width(column_width(5)),
            muted("RESULT").width(column_width(5)),
            muted("P&L").width(column_width(3)),
        ]
        .spacing(10)
        .padding([10, 14]);

        let mut rows = column![].spacing(2).padding([0, 6]);
        for (i, e) in list.iter().take(ROWS).enumerate() {
            // the first screenful arrives one row after another
            rows = rows.push(if i < 14 {
                motion::reveal(
                    self.line(e),
                    motion::key(&e.id),
                    0.1 + i as f32 * 0.035,
                    Behind::Card,
                )
                .into()
            } else {
                self.line(e)
            });
        }
        if list.len() > ROWS {
            rows = rows.push(muted(format!("Showing the latest {ROWS}.")));
        }
        column![head, scrollable(rows).height(Length::Fill)].into()
    }

    fn line<'a>(&'a self, e: &'a Entry) -> Element<'a, Message> {
        let column_width = |n| Length::FillPortion(n);
        let kind = e.kind();
        let active = self.selected.as_ref() == Some(&e.id);
        let be = kind == Kind::Breakeven;

        let open = button(
            row![
                muted(date(e.closed_at)).width(column_width(5)),
                row![
                    text(e.symbol.as_str()),
                    text(if e.long { "LONG" } else { "SHORT" })
                        .size(style::text_size::SMALL)
                        .style(if e.long { text::success } else { text::danger }),
                ]
                .spacing(6)
                .width(column_width(5)),
                muted(format!("{} → {}", number(e.entry), number(e.exit))).width(column_width(5)),
                row![
                    text(result_name(e))
                        .size(style::text_size::SMALL)
                        .style(kind_tone(kind)),
                    button(text("BE").size(10))
                        .padding([2, 5])
                        .style(if be { ghost } else { button::text })
                        .on_press(Message::Breakeven(e.id.clone(), Some(!be))),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(column_width(5)),
                text(format!("{:+.2}", e.pnl))
                    .style(kind_tone(kind))
                    .width(column_width(3)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([8, 8])
        .style(move |t: &Theme, status| {
            let alpha = if active {
                0.11
            } else if status == button::Status::Hovered {
                0.06
            } else {
                0.0
            };
            button::Style {
                background: Some(t.palette().text.scale_alpha(alpha).into()),
                text_color: t.palette().text,
                border: iced::border::rounded(8),
                ..button::Style::default()
            }
        })
        .on_press(Message::Select(e.id.clone()));

        let id = e.id.clone();
        row![
            checkbox(self.checked.contains(&e.id))
                .on_toggle(move |on| Message::Check(id.clone(), on)),
            open,
        ]
        .spacing(2)
        .padding([0, 8])
        .align_y(Alignment::Center)
        .into()
    }

    fn detail(&self) -> Element<'_, Message> {
        let Some(e) = self.entry() else {
            return container(muted("Select a trade to see its full details."))
                .center(Length::Fill)
                .into();
        };
        let kind = e.kind();
        let plan = e.plan.as_ref();
        let be = kind == Kind::Breakeven;

        let mut mark_be = row![
            action(if be {
                "Not breakeven"
            } else {
                "Mark as breakeven"
            })
            .on_press(Message::Breakeven(e.id.clone(), Some(!be)))
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        mark_be = if e.breakeven.is_some() {
            mark_be
                .push(action("Reset to automatic").on_press(Message::Breakeven(e.id.clone(), None)))
        } else {
            mark_be.push(muted("automatic"))
        };

        let r = e
            .r_multiple()
            .map_or_else(String::new, |r| format!(", {r:+.2}R"));

        let compare = |name: &'static str, planned: String, actual: String| {
            row![
                muted(name).width(Length::FillPortion(2)),
                text(planned).width(Length::FillPortion(3)),
                text(actual).width(Length::FillPortion(3)),
            ]
        };
        let planned_exit = plan.map_or_else(
            || "-".to_string(),
            |p| match e.exit_reason() {
                Some("Stop loss") => format!("SL {}", number(p.stop_loss)),
                Some("Take profit") => format!("TP {}", number(p.take_profit)),
                _ => format!("TP {} / SL {}", number(p.take_profit), number(p.stop_loss)),
            },
        );
        let table = column![
            row![
                space::horizontal().width(Length::FillPortion(2)),
                muted("PLANNED").width(Length::FillPortion(3)),
                muted("ACTUAL").width(Length::FillPortion(3)),
            ],
            compare(
                "Entry",
                optional(plan.map(|p| p.entry), number),
                number(e.entry)
            ),
            compare("Exit", planned_exit, number(e.exit)),
            compare("Size", optional(plan.map(|p| p.qty), number), number(e.qty)),
            compare(
                "P&L",
                optional(
                    plan.map(|p| if e.pnl >= 0.0 {
                        p.net_profit
                    } else {
                        -p.loss_with_fees
                    }),
                    |v| format!("{v:+.2}")
                ),
                format!("{:+.2}", e.pnl)
            ),
        ]
        .spacing(6);

        let details = column![
            pair("Exchange", e.venue.clone()),
            pair(
                "Leverage",
                if e.leverage > 0.0 {
                    format!("{}x", number(e.leverage))
                } else {
                    "-".to_string()
                }
            ),
            pair("Quantity", number(e.qty)),
            pair("Notional at entry", format!("{:.2} USDT", e.entry * e.qty)),
            pair("Fees paid", optional(e.fees, |v| format!("{v:.2} USDT"))),
            pair(
                "Planned risk",
                optional(plan.map(|p| p.risk), |v| format!("{v:.2} USDT"))
            ),
            pair(
                "Planned reward : risk",
                optional(plan.and_then(|p| p.reward_to_risk()), |v| format!(
                    "1 : {v:.2}"
                ))
            ),
            pair(
                "Balance at entry",
                optional(plan.map(|p| p.balance), |v| format!("{v:.2} USDT"))
            ),
        ]
        .spacing(5);

        let stars = (1..=5u8).fold(row![].spacing(2), |stars, i| {
            stars.push(
                button(text(if i <= e.rating { "★" } else { "☆" }).size(22))
                    .padding([0, 2])
                    .style(button::text)
                    .on_press(Message::Rate(i)),
            )
        });

        let mut tags = row![].spacing(6).align_y(Alignment::Center);
        for tag in &e.tags {
            tags = tags.push(action(format!("{tag}  ×")).on_press(Message::RemoveTag(tag.clone())));
        }

        let mut title = row![
            text(format!(
                "{} {}",
                e.symbol,
                if e.long { "LONG" } else { "SHORT" }
            ))
            .size(20),
            text(format!("{kind:?}").to_uppercase())
                .size(style::text_size::SMALL)
                .style(kind_tone(kind)),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        if let Some(reason) = e.exit_reason() {
            title = title.push(muted(reason));
        }

        let body = column![
            title,
            mark_be,
            muted(match plan {
                Some(p) => format!(
                    "Closed {}, opened from this app {}",
                    date(e.closed_at),
                    date(p.placed_at)
                ),
                None => format!("Closed {}, imported from {}", date(e.closed_at), e.venue),
            }),
            text(format!("{:+.2} USDT", e.pnl))
                .size(28)
                .style(kind_tone(kind)),
            muted(format!("Net of fees as reported by {}{r}", e.venue)),
            section("PLAN VS RESULT"),
            table,
            section("DETAILS"),
            details,
            section("RATING"),
            stars,
            section("TAGS"),
            tags.wrap(),
            text_input("Add tag, then Enter", &self.tag)
                .on_input(Message::TagTyped)
                .on_submit(Message::AddTag)
                .padding(7)
                .width(200),
            section("NOTES (saved as you type)"),
            text_editor(&self.note)
                .placeholder("What was the setup? Did you follow the plan? What would you change?")
                .on_action(Message::Note)
                .height(130)
                .padding(10),
            action("Delete this entry")
                .style(danger_ghost)
                .on_press(Message::AskDelete(vec![e.id.clone()])),
        ]
        .spacing(6)
        .padding(16);

        motion::reveal(
            scrollable(body).height(Length::Fill),
            motion::key(&e.id),
            0.0,
            Behind::Card,
        )
        .into()
    }
}
