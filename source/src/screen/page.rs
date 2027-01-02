//! Pieces shared by the Logic AI and Journal pages.

use crate::style;
use iced::{
    Border, Element, Length, Theme,
    widget::{container, text},
};

pub fn muted<'a>(content: impl text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(content)
        .size(style::text_size::SMALL)
        .style(|t: &Theme| text::Style {
            color: Some(t.palette().text.scale_alpha(0.6)),
        })
}

pub fn card_style(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(theme.extended_palette().background.weakest.color.into()),
        border: Border {
            width: 1.0,
            radius: 12.0.into(),
            color: theme.palette().text.scale_alpha(0.10),
        },
        ..container::Style::default()
    }
}

pub fn card<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> container::Container<'a, M> {
    container(content)
        .padding(14)
        .width(Length::Fill)
        .style(card_style)
}
