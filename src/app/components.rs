use std::time::Duration;

use iced::widget::{column, container, text, tooltip};
use iced::{Alignment, Color, Element, Length};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::theme::{FOREGROUND, MUTED, badge_style, surface_style};
use crate::typography::{BODY_SIZE, CODE_FONT, MICRO_SIZE, SECTION_SIZE};

pub(super) fn middle_elide(value: &str, max_columns: usize) -> String {
    if UnicodeWidthStr::width(value) <= max_columns {
        return value.to_owned();
    }
    if max_columns == 0 {
        return String::new();
    }
    if max_columns == 1 {
        return "…".to_owned();
    }

    let content_columns = max_columns - 1;
    let prefix_columns = content_columns / 3;
    let suffix_columns = content_columns - prefix_columns;
    let prefix_end = prefix_end_for_width(value, prefix_columns);
    let suffix_start = suffix_start_for_width(value, suffix_columns);

    format!("{}…{}", &value[..prefix_end], &value[suffix_start..])
}

fn prefix_end_for_width(value: &str, max_columns: usize) -> usize {
    let mut columns = 0;
    let mut end = 0;
    for (index, character) in value.char_indices() {
        let width = UnicodeWidthChar::width(character).unwrap_or(0);
        if columns + width > max_columns {
            break;
        }
        columns += width;
        end = index + character.len_utf8();
    }
    end
}

fn suffix_start_for_width(value: &str, max_columns: usize) -> usize {
    let mut columns = 0;
    let mut start = value.len();
    for (index, character) in value.char_indices().rev() {
        let width = UnicodeWidthChar::width(character).unwrap_or(0);
        if columns + width > max_columns {
            break;
        }
        columns += width;
        start = index;
    }
    start
}

pub(super) fn elided_label<'a, Message: 'a>(
    value: &'a str,
    max_columns: usize,
    size: f32,
) -> Element<'a, Message> {
    elided_label_with_tooltip(value, value, max_columns, size)
}

pub(super) fn elided_label_with_tooltip<'a, Message: 'a>(
    label: &str,
    tooltip_value: &'a str,
    max_columns: usize,
    size: f32,
) -> Element<'a, Message> {
    elided_label_with_tooltip_color(label, tooltip_value, max_columns, size, FOREGROUND)
}

pub(super) fn owned_label_with_tooltip<Message: 'static>(
    label: &str,
    tooltip_value: String,
    max_columns: usize,
    size: f32,
    color: Color,
) -> Element<'static, Message> {
    elided_label_with_tooltip_color(label, tooltip_value, max_columns, size, color)
}

fn elided_label_with_tooltip_color<'a, Message: 'a>(
    label: &str,
    tooltip_value: impl text::IntoFragment<'a>,
    max_columns: usize,
    size: f32,
    color: Color,
) -> Element<'a, Message> {
    tooltip(
        text(middle_elide(label, max_columns))
            .font(CODE_FONT)
            .size(size)
            .color(color),
        container(
            text(tooltip_value)
                .font(CODE_FONT)
                .size(BODY_SIZE)
                .wrapping(text::Wrapping::WordOrGlyph)
                .color(FOREGROUND),
        )
        .max_width(360)
        .padding([6, 8])
        .style(surface_style),
        tooltip::Position::Bottom,
    )
    .delay(Duration::from_millis(400))
    .into()
}

pub(super) fn badge<'a, Message: 'a>(
    label: impl Into<String>,
    color: Color,
) -> Element<'a, Message> {
    container(text(label.into()).size(MICRO_SIZE).color(color))
        .padding([2, 6])
        .style(move |_theme| badge_style(color))
        .into()
}

pub(super) fn centered_label<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
    size: f32,
) -> Element<'a, Message> {
    container(text(label).size(size))
        .center_x(Length::Fill)
        .into()
}

pub(super) fn centered_icon<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
    size: f32,
) -> Element<'a, Message> {
    container(text(label).size(size))
        .center(Length::Fill)
        .into()
}

pub(super) fn empty_state<'a, Message: 'a>(
    title: &'a str,
    description: &'a str,
) -> Element<'a, Message> {
    container(
        column![
            text(title).size(SECTION_SIZE).color(FOREGROUND),
            text(description).size(BODY_SIZE).color(MUTED),
        ]
        .align_x(Alignment::Center)
        .spacing(5),
    )
    .width(Length::Fill)
    .max_width(420)
    .padding([20, 10])
    .center_x(Length::Fill)
    .style(surface_style)
    .into()
}

pub(super) fn comment_count_label(count: usize) -> String {
    if count == 1 {
        "1 comment".to_owned()
    } else {
        format!("{count} comments")
    }
}

#[cfg(test)]
mod tests;
