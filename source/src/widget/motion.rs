//! Logilator's animations. Each one redraws only while it is moving.

use iced::widget::canvas::{self, Action, Canvas, Frame, Geometry, Path, Text};
use iced::widget::image::Handle;
use iced::{Element, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::sync::{LazyLock, OnceLock};
use std::time::{Duration, Instant};

pub const UI_FONT: Font = Font::with_name("Inter");
const BOLD: Font = Font {
    weight: iced::font::Weight::Semibold,
    ..UI_FONT
};

/// The "LOG" letters from the logo.
static MARK: LazyLock<Handle> = LazyLock::new(|| {
    Handle::from_rgba(
        256,
        256,
        include_bytes!("../../assets/app-icon/logilator-mark.rgba").as_slice(),
    )
});

pub fn mark<'a, M: 'a>(size: u32) -> Element<'a, M> {
    iced::widget::image(MARK.clone())
        .width(size)
        .height(size)
        .into()
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

/// A value on a critically damped spring: no overshoot, and a new target
/// keeps the current speed, so a change of mind never jerks.
#[derive(Default)]
pub struct Glide {
    from: f32,
    to: f32,
    speed: f32,
    since: Option<Instant>,
}

impl Glide {
    /// Higher is quicker.
    const STIFFNESS: f32 = 18.0;
    const SETTLED: f32 = 0.65;

    /// Position and speed.
    fn at(&self, now: Instant) -> (f32, f32) {
        let Some(since) = self.since else {
            return (self.to, 0.0);
        };
        let t = now.saturating_duration_since(since).as_secs_f32();
        if t >= Self::SETTLED {
            return (self.to, 0.0);
        }
        let w = Self::STIFFNESS;
        let offset = self.from - self.to;
        let push = self.speed + w * offset;
        let decay = (-w * t).exp();
        (
            self.to + (offset + push * t) * decay,
            (self.speed - w * push * t) * decay,
        )
    }

    fn moving(&self, now: Instant) -> bool {
        self.since
            .is_some_and(|t| now.saturating_duration_since(t).as_secs_f32() < Self::SETTLED)
    }

    fn value(&self, now: Instant) -> f32 {
        self.at(now).0
    }

    /// Aims at `target`; true while another frame is needed.
    fn aim(&mut self, target: f32, now: Instant) -> bool {
        if (target - self.to).abs() > f32::EPSILON {
            (self.from, self.speed) = self.at(now);
            self.to = target;
            self.since = Some(now);
        }
        self.moving(now)
    }
}

fn redraw<M>(moving: bool) -> Option<Action<M>> {
    moving.then(Action::request_redraw)
}

fn label(content: String, at: Point, size: f32, color: iced::Color, font: Font) -> Text {
    Text {
        content,
        position: at,
        color,
        size: Pixels(size),
        font,
        ..Text::default()
    }
}

// Large number that counts to each new value.
struct Counter {
    value: f32,
    decimals: usize,
    suffix: &'static str,
    /// green above zero, red below
    signed: bool,
    size: f32,
}

impl<M> canvas::Program<M> for Counter {
    type State = Glide;

    fn update(
        &self,
        state: &mut Glide,
        _: &canvas::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<Action<M>> {
        redraw(state.aim(self.value, Instant::now()))
    }

    fn draw(
        &self,
        state: &Glide,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let now = Instant::now();
        let shown = if state.moving(now) {
            state.value(now)
        } else {
            self.value
        };
        frame.fill_text(label(
            format!("{shown:.*}{}", self.decimals, self.suffix),
            Point::ORIGIN,
            self.size,
            match self.signed {
                true if self.value > 0.0 => theme.palette().success,
                true if self.value < 0.0 => theme.palette().danger,
                _ => theme.palette().text,
            },
            BOLD,
        ));
        vec![frame.into_geometry()]
    }
}

pub fn counter<'a, M: 'a>(value: f64, decimals: usize) -> Element<'a, M> {
    Canvas::new(Counter {
        value: value as f32,
        decimals,
        suffix: "",
        signed: false,
        size: 28.0,
    })
    .width(Length::Fill)
    .height(36)
    .into()
}

/// A counting number for a stat card.
pub fn figure<'a, M: 'a>(
    value: f64,
    decimals: usize,
    suffix: &'static str,
    signed: bool,
) -> Element<'a, M> {
    Canvas::new(Counter {
        value: value as f32,
        decimals,
        suffix,
        signed,
        size: 22.0,
    })
    .width(Length::Fill)
    .height(30)
    .into()
}

// Risk (red) against reward (green), drawn to scale.
struct Ratio(f32);

impl<M> canvas::Program<M> for Ratio {
    type State = Glide;

    fn update(
        &self,
        state: &mut Glide,
        _: &canvas::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<Action<M>> {
        // share of the bar that is reward
        let share = self.0 / (self.0 + 1.0);
        redraw(state.aim(share, Instant::now()))
    }

    fn draw(
        &self,
        state: &Glide,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let reward = state.value(Instant::now());
        let (w, h) = (bounds.width, bounds.height);
        let split = w * (1.0 - reward);
        let round = |x: f32, width: f32| {
            Path::rounded_rectangle(
                Point::new(x, 0.0),
                Size::new(width.max(0.0), h),
                (h / 2.0).into(),
            )
        };
        frame.fill(&round(0.0, split - 1.0), theme.palette().danger);
        frame.fill(
            &round(split + 1.0, w - split - 1.0),
            theme.palette().success,
        );
        vec![frame.into_geometry()]
    }
}

pub fn ratio<'a, M: 'a>(reward_per_risk: f64) -> Element<'a, M> {
    Canvas::new(Ratio(reward_per_risk.clamp(0.05, 20.0) as f32))
        .width(Length::Fill)
        .height(6)
        .into()
}

// Long / Short switch with a sliding highlight.
struct Switch<M> {
    short: bool,
    on_select: fn(bool) -> M,
}

#[derive(Default)]
pub struct SwitchState {
    slide: Glide,
    ready: bool,
}

impl<M> canvas::Program<M> for Switch<M> {
    type State = SwitchState;

    fn update(
        &self,
        state: &mut SwitchState,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<M>> {
        let target = if self.short { 1.0 } else { 0.0 };
        if !state.ready {
            state.ready = true;
            state.slide.from = target;
            state.slide.to = target;
        }
        if let canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && let Some(at) = cursor.position_in(bounds)
        {
            let short = at.x > bounds.width / 2.0;
            return Some(Action::publish((self.on_select)(short)).and_capture());
        }
        redraw(state.slide.aim(target, Instant::now()))
    }

    fn draw(
        &self,
        state: &SwitchState,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let palette = theme.palette();
        let slide = if state.ready {
            state.slide.value(Instant::now())
        } else if self.short {
            1.0
        } else {
            0.0
        };
        let (w, h) = (bounds.width, bounds.height);
        let pill = |x: f32, y: f32, width: f32, height: f32| {
            Path::rounded_rectangle(
                Point::new(x, y),
                Size::new(width, height),
                (height / 2.0).into(),
            )
        };
        frame.fill(&pill(0.0, 0.0, w, h), palette.text.scale_alpha(0.06));
        let mix = |a: f32, b: f32| a + (b - a) * slide;
        let color = iced::Color::from_rgb(
            mix(palette.success.r, palette.danger.r),
            mix(palette.success.g, palette.danger.g),
            mix(palette.success.b, palette.danger.b),
        );
        let half = w / 2.0;
        frame.fill(
            &pill(3.0 + slide * (half - 3.0), 3.0, half - 3.0, h - 6.0),
            color,
        );
        for (text, x, active) in [
            ("Long", half / 2.0, slide < 0.5),
            ("Short", half * 1.5, slide >= 0.5),
        ] {
            let ink = if active {
                palette.background
            } else {
                palette.text.scale_alpha(0.65)
            };
            frame.fill_text(Text {
                align_x: iced::alignment::Horizontal::Center.into(),
                align_y: iced::alignment::Vertical::Center,
                ..label(text.to_string(), Point::new(x, h / 2.0), 13.0, ink, BOLD)
            });
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _: &SwitchState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

pub fn side_switch<'a, M: 'a>(short: bool, on_select: fn(bool) -> M) -> Element<'a, M> {
    Canvas::new(Switch { short, on_select })
        .width(Length::Fill)
        .height(36)
        .into()
}

// Logo that rises into place, and grows a little under the pointer.
struct Logo;

#[derive(Default)]
pub struct LogoState {
    born: Option<Instant>,
    hover: Glide,
}

const RISE_SECONDS: f32 = 0.7;

impl<M> canvas::Program<M> for Logo {
    type State = LogoState;

    fn update(
        &self,
        state: &mut LogoState,
        _: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<M>> {
        let now = Instant::now();
        let born = *state.born.get_or_insert(now);
        let over = if cursor.is_over(bounds) { 1.0 } else { 0.0 };
        let hovering = state.hover.aim(over, now);
        redraw(hovering || now.duration_since(born).as_secs_f32() < RISE_SECONDS)
    }

    fn draw(
        &self,
        state: &LogoState,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let now = Instant::now();
        let t = state.born.map_or(0.0, |born| {
            ease_out(now.duration_since(born).as_secs_f32() / RISE_SECONDS)
        });
        let side = bounds.width * (0.86 + 0.06 * state.hover.value(now));
        let x = (bounds.width - side) / 2.0;
        let y = (bounds.height - side) / 2.0 + (1.0 - t) * 10.0;
        frame.draw_image(
            Rectangle::new(Point::new(x, y), Size::new(side, side)),
            canvas::Image::new(MARK.clone()).opacity(t),
        );
        vec![frame.into_geometry()]
    }
}

pub fn logo<'a, M: 'a>(size: u32) -> Element<'a, M> {
    Canvas::new(Logo).width(size).height(size).into()
}

// Opening screen, once per run.
struct Intro;

const INTRO_SECONDS: f32 = 1.5;
static STARTED: OnceLock<Instant> = OnceLock::new();

impl<M> canvas::Program<M> for Intro {
    type State = ();

    fn update(
        &self,
        _: &mut (),
        _: &canvas::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<Action<M>> {
        let started = STARTED.get_or_init(Instant::now);
        redraw(started.elapsed().as_secs_f32() < INTRO_SECONDS)
    }

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let t = STARTED.get().map_or(0.0, |s| s.elapsed().as_secs_f32());
        if t >= INTRO_SECONDS {
            return Vec::new();
        }
        let mut frame = Frame::new(renderer, bounds.size());
        let enter = ease_out(t / 0.6);
        // everything fades away over the last 0.4 seconds
        let leave = ((INTRO_SECONDS - t) / 0.4).clamp(0.0, 1.0);
        frame.fill_rectangle(
            Point::ORIGIN,
            bounds.size(),
            theme.palette().background.scale_alpha(leave),
        );
        let side = 150.0 * (0.9 + 0.1 * enter);
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        frame.draw_image(
            Rectangle::new(
                Point::new(center.x - side / 2.0, center.y - side / 2.0),
                Size::new(side, side),
            ),
            canvas::Image::new(MARK.clone()).opacity(enter * leave),
        );
        // a thin line drawing out under the logo
        let width = 120.0 * ease_out((t - 0.2) / 0.8);
        frame.fill_rectangle(
            Point::new(center.x - width / 2.0, center.y + 72.0),
            Size::new(width, 1.0),
            theme.palette().text.scale_alpha(0.5 * leave),
        );
        vec![frame.into_geometry()]
    }
}

pub fn intro<'a, M: 'a>() -> Element<'a, M> {
    Canvas::new(Intro)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

// Page tabs. The bar waits above the window and slides down when the pointer
// reaches the top, or for a moment after the Tab key.
struct Tabs<M> {
    selected: usize,
    /// changes with every Tab key press
    pulse: u64,
    on_select: fn(usize) -> M,
}

const TAB_NAMES: [&str; 3] = ["Main", "Logic AI", "Journal"];
const TAB_WIDTH: f32 = 112.0;
const HINT_WIDTH: f32 = 52.0;
const BAR_WIDTH: f32 = 8.0 + TAB_WIDTH * 3.0 + HINT_WIDTH;
const BAR_HEIGHT: f32 = 40.0;
const BAR_TOP: f32 = 8.0;
/// How long the bar stays after the Tab key, and after a click.
const PEEK: Duration = Duration::from_millis(1100);
const LINGER: Duration = Duration::from_millis(420);

#[derive(Default)]
pub struct TabsState {
    slide: Glide,
    drop: Glide,
    pulse: u64,
    until: Option<Instant>,
    /// set by a click, so the bar leaves although the pointer is still there
    dismissed: bool,
    hover: Option<usize>,
    ready: bool,
}

/// Where the bar is, for a given amount of "shown".
fn bar_at(bounds: Rectangle, shown: f32) -> Rectangle {
    Rectangle::new(
        Point::new(
            (bounds.width - BAR_WIDTH) / 2.0,
            BAR_TOP - (1.0 - shown) * (BAR_HEIGHT + BAR_TOP + 4.0),
        ),
        Size::new(BAR_WIDTH, BAR_HEIGHT),
    )
}

fn tab_at(bar: Rectangle, at: Option<Point>) -> Option<usize> {
    let at = at.filter(|p| bar.contains(*p))?;
    let index = ((at.x - bar.x - 4.0) / TAB_WIDTH).floor();
    (0.0..TAB_NAMES.len() as f32)
        .contains(&index)
        .then_some(index as usize)
}

impl<M> canvas::Program<M> for Tabs<M> {
    type State = TabsState;

    fn update(
        &self,
        state: &mut TabsState,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<M>> {
        let now = Instant::now();
        let target = self.selected as f32;
        if !state.ready {
            state.ready = true;
            state.pulse = self.pulse;
            state.slide.from = target;
            state.slide.to = target;
        }
        if state.pulse != self.pulse {
            state.pulse = self.pulse;
            state.until = Some(now + PEEK);
        }

        let at = cursor.position_in(bounds);
        let open = state.drop.to > 0.5;
        // a thin strip wakes the bar; once open the whole bar area holds it
        let reach = if open {
            BAR_TOP + BAR_HEIGHT + 16.0
        } else {
            22.0
        };
        let near = at.is_some_and(|p| {
            p.y < reach && (p.x - bounds.width / 2.0).abs() < BAR_WIDTH / 2.0 + 60.0
        });
        if !near {
            state.dismissed = false;
        }

        let shown = state.drop.value(now);
        let bar = bar_at(bounds, shown);
        if let canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && at.is_some_and(|p| bar.contains(p))
        {
            let Some(tab) = tab_at(bar, at) else {
                return Some(Action::capture());
            };
            state.dismissed = true;
            state.until = Some(now + LINGER);
            return Some(Action::publish((self.on_select)(tab)).and_capture());
        }

        let waiting = state.until.filter(|t| *t > now);
        let visible = waiting.is_some() || (near && !state.dismissed);
        let hover = tab_at(bar, at);
        let changed = hover != state.hover;
        state.hover = hover;

        let dropping = state.drop.aim(if visible { 1.0 } else { 0.0 }, now);
        let sliding = state.slide.aim(target, now);
        if dropping || sliding || changed {
            Some(Action::request_redraw())
        } else {
            waiting.map(Action::request_redraw_at)
        }
    }

    fn draw(
        &self,
        state: &TabsState,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let palette = theme.palette();
        let now = Instant::now();
        let shown = state.drop.value(now);
        let rounded = |x: f32, y: f32, width: f32, height: f32, radius: f32| {
            Path::rounded_rectangle(Point::new(x, y), Size::new(width, height), radius.into())
        };
        // a small handle shows where the bar lives
        frame.fill(
            &rounded(bounds.width / 2.0 - 22.0, 2.0, 44.0, 3.0, 1.5),
            palette.text.scale_alpha(0.25 * (1.0 - shown)),
        );
        if shown <= 0.001 {
            return vec![frame.into_geometry()];
        }
        let slide = if state.ready {
            state.slide.value(now)
        } else {
            self.selected as f32
        };
        let bar = bar_at(bounds, shown);
        let shape = rounded(bar.x, bar.y, bar.width, bar.height, 12.0);
        frame.fill(&shape, palette.background);
        frame.fill(&shape, palette.text.scale_alpha(0.07));
        frame.stroke(
            &shape,
            canvas::Stroke::default()
                .with_color(palette.text.scale_alpha(0.16))
                .with_width(1.0),
        );
        frame.fill(
            &rounded(
                bar.x + 4.0 + slide * TAB_WIDTH,
                bar.y + 4.0,
                TAB_WIDTH,
                bar.height - 8.0,
                9.0,
            ),
            palette.text,
        );
        let middle = bar.y + bar.height / 2.0;
        let centred = |content: &str, x: f32, size: f32, color: iced::Color| Text {
            align_x: iced::alignment::Horizontal::Center.into(),
            align_y: iced::alignment::Vertical::Center,
            ..label(
                content.to_string(),
                Point::new(x, middle),
                size,
                color,
                BOLD,
            )
        };
        for (i, name) in TAB_NAMES.iter().enumerate() {
            // the ink darkens as the pill arrives
            let under = (1.0 - (slide - i as f32).abs()).clamp(0.0, 1.0);
            let rest = if state.hover == Some(i) { 1.0 } else { 0.6 };
            let mix = |a: f32, b: f32| a + (b - a) * under;
            let ink = iced::Color {
                r: mix(palette.text.r, palette.background.r),
                g: mix(palette.text.g, palette.background.g),
                b: mix(palette.text.b, palette.background.b),
                a: mix(rest, 1.0),
            };
            let x = bar.x + 4.0 + TAB_WIDTH * (i as f32 + 0.5);
            frame.fill_text(centred(name, x, 13.0, ink));
        }
        frame.fill_text(centred(
            "Tab",
            bar.x + bar.width - HINT_WIDTH / 2.0 - 2.0,
            11.0,
            palette.text.scale_alpha(0.45),
        ));
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &TabsState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        let bar = bar_at(bounds, state.drop.value(Instant::now()));
        match cursor.position_in(bounds) {
            Some(p) if bar.contains(p) => {
                if tab_at(bar, Some(p)).is_some() {
                    mouse::Interaction::Pointer
                } else {
                    mouse::Interaction::Idle
                }
            }
            _ => mouse::Interaction::default(),
        }
    }
}

pub fn tabs<'a, M: 'a>(selected: usize, pulse: u64, on_select: fn(usize) -> M) -> Element<'a, M> {
    Canvas::new(Tabs {
        selected,
        pulse,
        on_select,
    })
    .width(Length::Fill)
    .height(BAR_TOP + BAR_HEIGHT + 16.0)
    .into()
}

// A new page fades in from the background colour.
struct Fade(usize);

#[derive(Default)]
pub struct FadeState {
    page: Option<usize>,
    since: Option<Instant>,
}

const FADE_SECONDS: f32 = 0.32;

impl<M> canvas::Program<M> for Fade {
    type State = FadeState;

    fn update(
        &self,
        state: &mut FadeState,
        _: &canvas::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<Action<M>> {
        if state.page != Some(self.0) {
            // nothing to fade on the first page
            state.since = state.page.map(|_| Instant::now());
            state.page = Some(self.0);
        }
        redraw(
            state
                .since
                .is_some_and(|t| t.elapsed().as_secs_f32() < FADE_SECONDS),
        )
    }

    fn draw(
        &self,
        state: &FadeState,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let t = state
            .since
            .map_or(1.0, |t| t.elapsed().as_secs_f32() / FADE_SECONDS);
        if t >= 1.0 {
            return Vec::new();
        }
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(
            Point::ORIGIN,
            bounds.size(),
            theme.palette().background.scale_alpha(1.0 - ease_out(t)),
        );
        vec![frame.into_geometry()]
    }
}

pub fn fade<'a, M: 'a>(page: usize) -> Element<'a, M> {
    Canvas::new(Fade(page))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

// Three dots rising in turn while a reply is on its way.
struct Dots;

impl<M> canvas::Program<M> for Dots {
    type State = Option<Instant>;

    fn update(
        &self,
        state: &mut Option<Instant>,
        _: &canvas::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<Action<M>> {
        state.get_or_insert_with(Instant::now);
        redraw(true)
    }

    fn draw(
        &self,
        state: &Option<Instant>,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let t = state.map_or(0.0, |s| s.elapsed().as_secs_f32());
        for i in 0..3 {
            let wave = ((t * 6.0 - i as f32 * 0.8).sin()).max(0.0);
            frame.fill(
                &Path::circle(
                    Point::new(
                        5.0 + i as f32 * 12.0,
                        bounds.height / 2.0 + 2.0 - wave * 5.0,
                    ),
                    3.0,
                ),
                theme.palette().text.scale_alpha(0.35 + 0.5 * wave),
            );
        }
        vec![frame.into_geometry()]
    }
}

pub fn typing<'a, M: 'a>() -> Element<'a, M> {
    Canvas::new(Dots).width(36).height(18).into()
}

// Running profit, drawn in from the left.
struct Curve(Vec<f32>);

#[derive(Default)]
pub struct CurveState {
    shown: Vec<f32>,
    since: Option<Instant>,
}

const DRAW_SECONDS: f32 = 1.0;

impl<M> canvas::Program<M> for Curve {
    type State = CurveState;

    fn update(
        &self,
        state: &mut CurveState,
        _: &canvas::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<Action<M>> {
        if state.shown != self.0 {
            state.shown.clone_from(&self.0);
            state.since = Some(Instant::now());
        }
        redraw(
            state
                .since
                .is_some_and(|t| t.elapsed().as_secs_f32() < DRAW_SECONDS),
        )
    }

    fn draw(
        &self,
        state: &CurveState,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let values = &self.0;
        if values.len() < 2 {
            return vec![frame.into_geometry()];
        }
        let low = values.iter().copied().fold(0.0_f32, f32::min);
        let high = values.iter().copied().fold(0.0_f32, f32::max);
        let span = (high - low).max(f32::EPSILON);
        let (w, h) = (bounds.width, bounds.height - 8.0);
        let at = |i: f32, v: f32| {
            Point::new(
                i / (values.len() - 1) as f32 * w,
                4.0 + (high - v) / span * h,
            )
        };
        // the zero line
        frame.fill_rectangle(
            at(0.0, 0.0),
            Size::new(w, 1.0),
            theme.palette().text.scale_alpha(0.12),
        );
        // slow at both ends
        let t = state
            .since
            .map_or(0.0, |t| t.elapsed().as_secs_f32() / DRAW_SECONDS)
            .clamp(0.0, 1.0);
        let progress = t * t * (3.0 - 2.0 * t);
        let reach = progress * (values.len() - 1) as f32;
        let whole = reach.floor() as usize;
        let path = Path::new(|b| {
            b.move_to(at(0.0, values[0]));
            for (i, v) in values.iter().enumerate().take(whole + 1).skip(1) {
                b.line_to(at(i as f32, *v));
            }
            if let Some(next) = values.get(whole + 1) {
                let v = values[whole] + (next - values[whole]) * reach.fract();
                b.line_to(at(reach, v));
            }
        });
        let color = if values[values.len() - 1] >= 0.0 {
            theme.palette().success
        } else {
            theme.palette().danger
        };
        frame.stroke(
            &path,
            canvas::Stroke::default().with_color(color).with_width(2.0),
        );
        vec![frame.into_geometry()]
    }
}

pub fn curve<'a, M: 'a>(values: Vec<f32>) -> Element<'a, M> {
    Canvas::new(Curve(values))
        .width(Length::Fill)
        .height(150)
        .into()
}

/// What lies behind the thing being revealed.
#[derive(Clone, Copy)]
pub enum Behind {
    Page,
    Card,
}

// A cover that melts away, so whatever is under it eases into view.
struct Veil {
    key: u64,
    delay: f32,
    behind: Behind,
}

#[derive(Default)]
pub struct VeilState {
    key: Option<u64>,
    since: Option<Instant>,
}

const VEIL_SECONDS: f32 = 0.45;

impl Veil {
    /// How much is still covered, from 1 down to 0.
    fn cover(&self, state: &VeilState, now: Instant) -> f32 {
        match state.since.filter(|_| state.key == Some(self.key)) {
            Some(since) => {
                let t = now.saturating_duration_since(since).as_secs_f32() - self.delay;
                1.0 - ease_out(t / VEIL_SECONDS)
            }
            None => 1.0,
        }
    }
}

impl<M> canvas::Program<M> for Veil {
    type State = VeilState;

    fn update(
        &self,
        state: &mut VeilState,
        _: &canvas::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<Action<M>> {
        let now = Instant::now();
        if state.key != Some(self.key) {
            state.key = Some(self.key);
            state.since = Some(now);
        }
        redraw(self.cover(state, now) > 0.0)
    }

    fn draw(
        &self,
        state: &VeilState,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let cover = self.cover(state, Instant::now());
        if cover <= 0.0 {
            return Vec::new();
        }
        let mut frame = Frame::new(renderer, bounds.size());
        let color = match self.behind {
            Behind::Page => theme.palette().background,
            Behind::Card => theme.extended_palette().background.weakest.color,
        };
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), color.scale_alpha(cover));
        vec![frame.into_geometry()]
    }
}

/// Eases `content` into view after `delay` seconds, again whenever `key` changes.
pub fn reveal<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    key: u64,
    delay: f32,
    behind: Behind,
) -> iced::widget::Stack<'a, M> {
    let veil = Canvas::new(Veil { key, delay, behind })
        .width(Length::Fill)
        .height(Length::Fill);
    iced::widget::stack![content.into(), veil]
}

/// A stable key for `reveal`.
pub fn key(value: impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// How far a new page still has to rise, in pixels.
pub fn rise(since: Option<Instant>) -> f32 {
    since.map_or(0.0, |t| {
        18.0 * (1.0 - ease_out(t.elapsed().as_secs_f32() / 0.5))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn glide_arrives_and_stops() {
        let start = Instant::now();
        let mut glide = Glide::default();
        assert!(glide.aim(10.0, start));
        let half = glide.value(start + Duration::from_millis(175));
        assert!(half > 0.0 && half < 10.0);
        let later = start + Duration::from_secs(1);
        assert!(!glide.aim(10.0, later));
        assert_eq!(glide.value(later), 10.0);
    }

    #[test]
    fn retargeting_keeps_the_speed_and_never_overshoots() {
        let start = Instant::now();
        let mut glide = Glide::default();
        glide.aim(10.0, start);
        let mid = start + Duration::from_millis(80);
        let before = glide.at(mid);
        glide.aim(20.0, mid);
        let after = glide.at(mid);
        assert!((before.0 - after.0).abs() < 1e-4 && (before.1 - after.1).abs() < 1e-3);
        for ms in 80..900 {
            assert!(glide.value(start + Duration::from_millis(ms)) <= 20.001);
        }
    }
}
