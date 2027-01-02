//! Logic AI page: chat that can offer trade values to the calculator. It cannot
//! place orders.

use super::dashboard::pane::calculator::{Calculator, Field, Hidden, Message as CalcMessage};
use super::page::{card, card_style, muted};
use crate::style;
use crate::widget::motion::{self, Behind};
use data::panel::calculator::Config;
use iced::{
    Alignment, Element, Length, Task,
    futures::{SinkExt, StreamExt, channel::mpsc, future},
    widget::{button, column, container, pick_list, row, scrollable, space, text, text_input},
};
use logilator_ai::{Key, Provider, Suggestion, Turn};

#[derive(Debug, Clone)]
pub enum Message {
    ProviderSelected(Provider),
    KeyTyped(Hidden),
    AccountTyped(String),
    Connect,
    Models(Provider, Result<Vec<String>, String>),
    ModelSelected(String),
    Disconnect,
    Typed(String),
    Send,
    Piece(u64, String),
    Finished(u64, Result<(), String>),
    Stop,
    NewChat,
    UseSuggestion,
}

#[derive(Default)]
pub struct Page {
    provider: Provider,
    key: Option<Key>,
    typed_key: Hidden,
    account: String,
    models: Vec<String>,
    model: Option<String>,
    connecting: bool,
    turns: Vec<Turn>,
    input: String,
    reply: String,
    /// Set while a reply is streaming.
    running: Option<iced::task::Handle>,
    /// Tells apart replies that were stopped or replaced.
    sequence: u64,
    suggestion: Option<Suggestion>,
    error: String,
}

/// The calculator values sent along with a question.
pub fn describe(c: &Config) -> String {
    format!(
        "side {}, balance {}, risk {}%, entry {}, stop loss {}, take profit {}, chart {}",
        if c.short { "short" } else { "long" },
        c.balance,
        c.risk_pct,
        c.entry,
        c.stop_loss,
        c.take_profit,
        c.chart
    )
}

/// Puts the offered values in the form. Ordering still needs its own review.
pub fn apply(s: &Suggestion, calculator: &mut Calculator) {
    // a running check or order keeps the form locked
    let _ = calculator.update(CalcMessage::SideSelected(s.short));
    let values = [
        (Field::Balance, s.balance),
        (Field::RiskPct, s.risk_pct),
        (Field::Entry, Some(s.entry)),
        (Field::StopLoss, Some(s.stop_loss)),
        (Field::TakeProfit, Some(s.take_profit)),
    ];
    for (field, value) in values {
        if let Some(value) = value {
            let _ = calculator.update(CalcMessage::Edited(field, value.to_string()));
        }
    }
}

fn reply_stream(
    provider: Provider,
    key: Key,
    model: String,
    turns: Vec<Turn>,
    context: String,
    sequence: u64,
) -> Task<Message> {
    Task::run(
        iced::stream::channel(100, async move |mut output| {
            let (sender, mut pieces) = mpsc::unbounded();
            let request =
                logilator_ai::chat(provider, &key, &model, &turns, &context, move |piece| {
                    let _ = sender.unbounded_send(piece);
                });
            let forward = async {
                while let Some(piece) = pieces.next().await {
                    let _ = output.send(Message::Piece(sequence, piece)).await;
                }
            };
            let (result, ()) = future::join(request, forward).await;
            let _ = output.send(Message::Finished(sequence, result)).await;
        }),
        |message| message,
    )
}

impl Page {
    /// Loads a stored key the first time the page is shown.
    pub fn open(&mut self) -> Task<Message> {
        if self.key.is_some() || self.connecting {
            return Task::none();
        }
        match logilator_ai::load_key(self.provider) {
            Some(key) => self.connect(key),
            None => Task::none(),
        }
    }

    fn connect(&mut self, key: Key) -> Task<Message> {
        self.connecting = true;
        self.error.clear();
        self.key = Some(key.clone());
        let provider = self.provider;
        Task::perform(
            async move { logilator_ai::models(provider, &key).await },
            move |result| Message::Models(provider, result),
        )
    }

    fn stop(&mut self) {
        if let Some(handle) = self.running.take() {
            handle.abort();
        }
        self.sequence += 1;
        let partial = std::mem::take(&mut self.reply);
        if !partial.is_empty() {
            self.turns.push(Turn {
                from_user: false,
                text: partial,
            });
        }
    }

    pub fn update(
        &mut self,
        message: Message,
        context: &str,
    ) -> (Task<Message>, Option<Suggestion>) {
        let mut task = Task::none();
        match message {
            Message::ProviderSelected(provider) => {
                if provider != self.provider {
                    self.stop();
                    // the conversation goes with the provider it was sent to
                    *self = Page {
                        provider,
                        sequence: self.sequence,
                        ..Page::default()
                    };
                    task = self.open();
                }
            }
            Message::KeyTyped(key) => self.typed_key = key,
            Message::AccountTyped(account) => self.account = account,
            Message::Connect => {
                let typed = Key {
                    key: self.typed_key.text().trim().to_string(),
                    account: self.account.trim().to_string(),
                };
                if typed.key.is_empty() {
                    self.error = "Paste your API key first.".into();
                } else {
                    task = self.connect(typed);
                }
            }
            Message::Models(provider, result) => {
                if provider != self.provider || !self.connecting {
                    return (task, None);
                }
                self.connecting = false;
                let result = result.and_then(|models| {
                    if models.is_empty() {
                        return Err("No chat models are available to this key.".into());
                    }
                    if let Some(key) = &self.key {
                        logilator_ai::save_key(provider, key)?;
                    }
                    Ok(models)
                });
                match result {
                    Ok(models) => {
                        self.model = models.first().cloned();
                        self.models = models;
                        self.typed_key = Hidden::default();
                    }
                    Err(e) => {
                        self.key = None;
                        self.error = e;
                    }
                }
            }
            Message::ModelSelected(model) => self.model = Some(model),
            Message::Disconnect => match logilator_ai::delete_key(self.provider) {
                Ok(()) => {
                    self.stop();
                    self.key = None;
                    self.models.clear();
                    self.model = None;
                }
                Err(e) => self.error = e,
            },
            Message::Typed(input) => {
                if input.len() <= 4000 {
                    self.input = input;
                }
            }
            Message::Send => {
                let question = self.input.trim().to_string();
                if !question.is_empty()
                    && self.running.is_none()
                    && let (Some(key), Some(model)) = (self.key.clone(), self.model.clone())
                {
                    self.input.clear();
                    self.error.clear();
                    self.suggestion = None;
                    self.turns.push(Turn {
                        from_user: true,
                        text: question,
                    });
                    self.sequence += 1;
                    let (stream, handle) = reply_stream(
                        self.provider,
                        key,
                        model,
                        self.turns.clone(),
                        context.to_string(),
                        self.sequence,
                    )
                    .abortable();
                    self.running = Some(handle);
                    task = stream;
                }
            }
            Message::Piece(sequence, piece) => {
                if sequence == self.sequence && self.reply.len() < 40_000 {
                    self.reply.push_str(&piece);
                }
            }
            Message::Finished(sequence, result) => {
                if sequence == self.sequence {
                    self.running = None;
                    let (shown, suggestion) =
                        logilator_ai::split_reply(&std::mem::take(&mut self.reply));
                    if !shown.is_empty() || suggestion.is_some() {
                        self.turns.push(Turn {
                            from_user: false,
                            text: shown,
                        });
                    }
                    match result {
                        Ok(()) => self.suggestion = suggestion,
                        Err(e) => self.error = e,
                    }
                }
            }
            Message::Stop => self.stop(),
            Message::NewChat => {
                self.stop();
                self.turns.clear();
                self.suggestion = None;
                self.error.clear();
            }
            // kept, in case there is no calculator to take it yet
            Message::UseSuggestion => return (task, self.suggestion.clone()),
        }
        (task, None)
    }

    pub fn view(&self) -> Element<'_, Message> {
        let connected = self.key.is_some() && !self.connecting;
        let mut header = row![
            motion::mark(34),
            column![
                text("Logic AI").size(24),
                muted("It can fill in the calculator. It cannot place orders."),
            ],
            space::horizontal(),
            pick_list(
                Provider::ALL,
                Some(self.provider),
                Message::ProviderSelected
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if connected {
            header = header
                .push(
                    pick_list(
                        self.models.as_slice(),
                        self.model.clone(),
                        Message::ModelSelected,
                    )
                    .width(260),
                )
                .push(
                    button(text("New chat"))
                        .style(button::secondary)
                        .on_press(Message::NewChat),
                )
                .push(
                    button(text("Remove key").size(style::text_size::SMALL))
                        .style(button::text)
                        .on_press(Message::Disconnect),
                );
        }

        let body: Element<'_, Message> = if connected {
            self.conversation()
        } else {
            self.setup()
        };

        container(column![header, body].spacing(12).padding(16).max_width(900))
            .center_x(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn setup(&self) -> Element<'_, Message> {
        let mut form = column![
            text(format!("Connect {}", self.provider)),
            muted(
                "Your key is kept in the system keychain. Your messages and the calculator \
                 values are sent to this provider."
            ),
        ]
        .spacing(10);
        if self.provider == Provider::Cloudflare {
            form = form.push(
                text_input("Account ID", &self.account)
                    .on_input(Message::AccountTyped)
                    .padding(10),
            );
        }
        form = form
            .push(
                text_input("API key", self.typed_key.text())
                    .secure(true)
                    .on_input(|v| Message::KeyTyped(Hidden::new(v)))
                    .on_submit(Message::Connect)
                    .padding(10),
            )
            .push(
                button(text(if self.connecting {
                    "Connecting..."
                } else {
                    "Connect"
                }))
                .padding([10, 22])
                .on_press_maybe((!self.connecting).then_some(Message::Connect)),
            );
        if !self.error.is_empty() {
            form = form.push(text(self.error.as_str()).style(text::danger));
        }
        container(
            motion::reveal(
                card(form).max_width(460),
                motion::key("setup"),
                0.08,
                Behind::Page,
            )
            .width(460),
        )
        .center(Length::Fill)
        .into()
    }

    fn conversation(&self) -> Element<'_, Message> {
        let bubble = |from_user: bool, content: &str| -> Element<'_, Message> {
            let inner = container(text(content.to_string()))
                .padding([10, 14])
                .max_width(640)
                .style(if from_user {
                    |t: &iced::Theme| container::Style {
                        background: Some(t.palette().text.scale_alpha(0.12).into()),
                        border: iced::border::rounded(14),
                        ..container::Style::default()
                    }
                } else {
                    card_style
                });
            let side = container(inner).width(Length::Fill);
            if from_user {
                side.align_right(Length::Fill).into()
            } else {
                side.into()
            }
        };

        let mut messages = column![].spacing(10).padding([4, 14]);
        if self.turns.is_empty() {
            messages = messages.push(muted(
                "Try: \"Long ETH at 2000, stop 1980, target 2040, risk 1%\"",
            ));
        }
        for (i, turn) in self.turns.iter().enumerate() {
            messages = messages.push(motion::reveal(
                bubble(turn.from_user, &turn.text),
                motion::key(("turn", i)),
                0.0,
                Behind::Page,
            ));
        }
        if self.running.is_some() {
            // the trade block is not for reading
            let shown = self.reply.split("```trade").next().unwrap_or_default();
            messages = messages.push(if shown.is_empty() {
                container(motion::typing()).padding([10, 14]).into()
            } else {
                bubble(false, shown)
            });
        }
        if let Some(s) = &self.suggestion {
            let offer = card(
                row![
                    column![
                        text(if s.short { "Short setup" } else { "Long setup" }),
                        muted(format!(
                            "Entry {}   Stop {}   Target {}",
                            s.entry, s.stop_loss, s.take_profit
                        )),
                    ]
                    .width(Length::Fill),
                    button(text("Use in calculator"))
                        .padding([8, 14])
                        .on_press(Message::UseSuggestion),
                ]
                .align_y(Alignment::Center),
            )
            .max_width(640);
            messages = messages.push(motion::reveal(
                offer,
                motion::key(("offer", self.sequence)),
                0.15,
                Behind::Page,
            ));
        }
        if !self.error.is_empty() {
            messages = messages.push(text(self.error.as_str()).style(text::danger));
        }

        let action = if self.running.is_some() {
            button(text("Stop"))
                .style(button::secondary)
                .on_press(Message::Stop)
        } else {
            button(text("Send"))
                .on_press_maybe((!self.input.trim().is_empty()).then_some(Message::Send))
        };

        column![
            scrollable(messages)
                .height(Length::Fill)
                .width(Length::Fill)
                .anchor_bottom(),
            row![
                text_input("Ask Logic AI", &self.input)
                    .on_input(Message::Typed)
                    .on_submit(Message::Send)
                    .padding(12),
                action.padding([12, 22]),
            ]
            .spacing(8),
        ]
        .spacing(10)
        .into()
    }
}
