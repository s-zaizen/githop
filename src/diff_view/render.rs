use std::collections::BTreeMap;

use iced::alignment;
use iced::widget::canvas;
use iced::{Color, Font, Pixels, Point, Rectangle, Size};

use super::layout::{CHARACTER_WIDTH, CODE_X, DiffMetrics, ROW_HEIGHT, display_columns};
use crate::model::{DiffFile, ReviewState};

pub(super) const CANVAS: Color = Color::from_rgb8(15, 18, 23);
pub(super) const SURFACE_HOVER: Color = Color::from_rgb8(31, 38, 48);
pub(super) const BORDER: Color = Color::from_rgb8(47, 55, 67);
pub(super) const MUTED: Color = Color::from_rgb8(145, 156, 171);
pub(super) const TEXT: Color = Color::from_rgb8(212, 219, 229);
pub(super) const ACCENT: Color = Color::from_rgb8(92, 145, 255);
pub(super) const ACCENT_SOFT: Color = Color::from_rgb8(31, 50, 83);
pub(super) const COMMENT: Color = Color::from_rgb8(176, 133, 255);
pub(super) const ADDED_BG: Color = Color::from_rgb8(20, 43, 34);
pub(super) const DELETED_BG: Color = Color::from_rgb8(49, 27, 33);
pub(super) const HUNK_BG: Color = Color::from_rgb8(24, 36, 54);
pub(super) const FOCUSED_BG: Color = Color::from_rgb8(43, 35, 62);
pub(super) const ADDED_TEXT: Color = Color::from_rgb8(103, 210, 145);
pub(super) const DELETED_TEXT: Color = Color::from_rgb8(244, 133, 148);
pub(super) const HUNK_TEXT: Color = Color::from_rgb8(121, 178, 255);

pub(super) fn fill_text(
    frame: &mut canvas::Frame,
    content: String,
    position: Point,
    color: Color,
    font: Font,
    size: f32,
    align_x: alignment::Horizontal,
) {
    let max_width = (display_columns(&content) as f32 * CHARACTER_WIDTH + 64.0).max(64.0);
    frame.fill_text(canvas::Text {
        content,
        position,
        color,
        size: Pixels(size),
        line_height: iced::widget::text::LineHeight::default(),
        font,
        align_x: match align_x {
            alignment::Horizontal::Left => iced::widget::text::Alignment::Left,
            alignment::Horizontal::Center => iced::widget::text::Alignment::Center,
            alignment::Horizontal::Right => iced::widget::text::Alignment::Right,
        },
        align_y: alignment::Vertical::Center,
        shaping: iced::widget::text::Shaping::Auto,
        max_width,
    });
}

pub(super) fn selection_marker(bounds: Option<(usize, usize)>, row: usize) -> Option<&'static str> {
    let (start, end) = bounds?;
    if row < start || row > end {
        None
    } else if start == end {
        Some("●")
    } else if row == start {
        Some("┌")
    } else if row == end {
        Some("└")
    } else {
        Some("│")
    }
}

pub(super) fn comment_markers(
    file: &DiffFile,
    metrics: &DiffMetrics,
    review: &ReviewState,
) -> BTreeMap<usize, usize> {
    let mut markers = BTreeMap::new();
    for comment in review
        .comments
        .iter()
        .filter(|comment| comment.anchor.file_id == file.id)
    {
        let Some(first) = metrics.row_index(comment.anchor.start) else {
            continue;
        };
        let Some(last) = metrics.row_index(comment.anchor.end) else {
            continue;
        };
        let (start, end) = if first <= last {
            (first, last)
        } else {
            (last, first)
        };
        let endpoints_are_valid = [start, end].into_iter().all(|index| {
            file.rows.get(index).is_some_and(|row| {
                row.hunk_id == comment.anchor.hunk_id && row.kind != crate::model::LineKind::Hunk
            })
        });
        if endpoints_are_valid {
            *markers.entry(start).or_insert(0) += 1;
        }
    }
    markers
}

pub(super) fn draw_scrollbar(
    frame: &mut canvas::Frame,
    row_count: usize,
    scroll_y: f32,
    bounds: Rectangle,
) {
    let content_height = row_count as f32 * ROW_HEIGHT;
    if content_height <= bounds.height || bounds.height <= 0.0 {
        return;
    }
    let track_height = bounds.height - 8.0;
    let thumb_height = (bounds.height / content_height * track_height).max(28.0);
    let travel = (track_height - thumb_height).max(0.0);
    let progress = scroll_y / (content_height - bounds.height).max(1.0);
    frame.fill_rectangle(
        Point::new(bounds.width - 5.0, 4.0 + progress * travel),
        Size::new(3.0, thumb_height),
        Color::from_rgba8(145, 156, 171, 0.55),
    );
}

pub(super) fn draw_horizontal_scrollbar(
    frame: &mut canvas::Frame,
    content_width: f32,
    scroll_x: f32,
    bounds: Rectangle,
) {
    if content_width <= bounds.width || bounds.width <= CODE_X {
        return;
    }

    let track_x = CODE_X;
    let track_width = (bounds.width - track_x - 9.0).max(0.0);
    if track_width <= 0.0 {
        return;
    }
    let content_code_width = (content_width - CODE_X).max(1.0);
    let viewport_code_width = (bounds.width - CODE_X).max(1.0);
    let thumb_width = (viewport_code_width / content_code_width * track_width)
        .clamp(28.0_f32.min(track_width), track_width);
    let travel = (track_width - thumb_width).max(0.0);
    let progress = scroll_x / (content_width - bounds.width).max(1.0);
    frame.fill_rectangle(
        Point::new(track_x + progress * travel, bounds.height - 4.0),
        Size::new(thumb_width, 2.0),
        Color::from_rgba8(145, 156, 171, 0.55),
    );
}
