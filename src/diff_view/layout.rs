use std::collections::BTreeMap;

use iced::mouse;
use iced::{Point, Rectangle};
use unicode_width::UnicodeWidthChar;

use crate::model::{DiffFile, FileId, HunkId, LineId, LineKind};

pub const ROW_HEIGHT: f32 = 25.0;
pub(super) const GUTTER_WIDTH: f32 = 32.0;
pub(super) const OLD_LINE_X: f32 = 72.0;
pub(super) const NEW_LINE_X: f32 = 118.0;
pub(super) const PREFIX_X: f32 = 140.0;
pub(super) const CODE_X: f32 = 160.0;
const EDGE_ZONE: f32 = 40.0;
pub(super) const MAX_AUTO_SCROLL_PX_PER_SECOND: f32 = 960.0;
pub(super) const CHARACTER_WIDTH: f32 = 7.9;
const TAB_WIDTH: usize = 4;
const RIGHT_CLIP_INSET: f32 = 8.0;

#[derive(Debug)]
pub struct DiffMetrics {
    pub(super) content_width: f32,
    row_indices: BTreeMap<LineId, usize>,
}

impl DiffMetrics {
    pub fn new(file: &DiffFile) -> Self {
        let longest = file
            .rows
            .iter()
            .filter(|row| row.kind != LineKind::Hunk)
            .map(|row| display_columns(row.display_text().as_ref()))
            .max()
            .unwrap_or(0);
        let row_indices = file
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| (row.id, index))
            .collect();

        Self {
            content_width: CODE_X + longest as f32 * CHARACTER_WIDTH + 32.0,
            row_indices,
        }
    }

    pub(super) fn row_index(&self, id: LineId) -> Option<usize> {
        self.row_indices.get(&id).copied()
    }
}

pub fn max_scroll_y(file: &DiffFile, viewport_height: f32) -> f32 {
    (file.rows.len() as f32 * ROW_HEIGHT - viewport_height.max(0.0)).max(0.0)
}

pub fn max_scroll_x(metrics: &DiffMetrics, viewport_width: f32) -> f32 {
    (metrics.content_width - viewport_width.max(0.0)).max(0.0)
}

pub(super) fn display_columns(text: &str) -> usize {
    text.chars().fold(0, next_column)
}

pub(super) fn expand_tabs(text: &str) -> String {
    let mut expanded = String::with_capacity(text.len());
    let mut columns = 0;
    for character in text.chars() {
        let next = next_column(columns, character);
        if character == '\t' {
            expanded.extend(std::iter::repeat_n(' ', next - columns));
        } else {
            expanded.push(character);
        }
        columns = next;
    }
    expanded
}

fn next_column(columns: usize, character: char) -> usize {
    if character == '\t' {
        columns + (TAB_WIDTH - columns % TAB_WIDTH)
    } else {
        columns + UnicodeWidthChar::width(character).unwrap_or(0)
    }
}

pub(super) fn row_text_clip(bounds: Rectangle, y: f32, left: f32) -> Option<Rectangle> {
    Rectangle {
        x: left,
        y,
        width: (bounds.width - RIGHT_CLIP_INSET - left).max(0.0),
        height: ROW_HEIGHT,
    }
    .intersection(&Rectangle::new(Point::ORIGIN, bounds.size()))
}

pub(super) fn visible_range(
    scroll_y: f32,
    height: f32,
    row_count: usize,
) -> std::ops::Range<usize> {
    if row_count == 0 || height <= 0.0 {
        return 0..0;
    }
    let start = (scroll_y.max(0.0) / ROW_HEIGHT).floor() as usize;
    let end = ((scroll_y.max(0.0) + height) / ROW_HEIGHT).ceil() as usize + 1;
    start.min(row_count)..end.min(row_count)
}

pub(super) fn row_at(file: &DiffFile, scroll_y: f32, local_y: f32) -> Option<usize> {
    if local_y < 0.0 {
        return None;
    }
    let row = ((scroll_y + local_y) / ROW_HEIGHT).floor() as usize;
    (row < file.rows.len()).then_some(row)
}

pub(super) fn target_at(
    file: &DiffFile,
    scroll_y: f32,
    local_y: f32,
) -> Option<(FileId, HunkId, LineId)> {
    let row = &file.rows[row_at(file, scroll_y, local_y)?];
    (row.kind != LineKind::Hunk).then_some((file.id, row.hunk_id, row.id))
}

pub(super) fn drag_scroll_velocity(local_y: f32, height: f32) -> f32 {
    if local_y < EDGE_ZONE {
        -((EDGE_ZONE - local_y) / EDGE_ZONE).clamp(0.0, 1.0) * MAX_AUTO_SCROLL_PX_PER_SECOND
    } else if local_y > height - EDGE_ZONE {
        ((local_y - (height - EDGE_ZONE)) / EDGE_ZONE).clamp(0.0, 1.0)
            * MAX_AUTO_SCROLL_PX_PER_SECOND
    } else {
        0.0
    }
}

pub(super) fn scroll_delta(delta: mouse::ScrollDelta, shift: bool) -> (f32, f32) {
    let (x, y) = match delta {
        mouse::ScrollDelta::Lines { x, y } => (-x * ROW_HEIGHT * 3.0, -y * ROW_HEIGHT * 3.0),
        mouse::ScrollDelta::Pixels { x, y } => (-x, -y),
    };

    if shift { (x + y, 0.0) } else { (x, y) }
}

pub(super) fn selectable_span(file: &DiffFile, row_index: usize) -> Option<(usize, usize)> {
    let origin = file.rows.get(row_index)?;
    if origin.kind == LineKind::Hunk {
        return None;
    }
    let mut start = row_index;
    let mut end = row_index;
    while start > 0
        && file.rows[start - 1].hunk_id == origin.hunk_id
        && file.rows[start - 1].kind != LineKind::Hunk
    {
        start -= 1;
    }
    while end + 1 < file.rows.len()
        && file.rows[end + 1].hunk_id == origin.hunk_id
        && file.rows[end + 1].kind != LineKind::Hunk
    {
        end += 1;
    }
    Some((start, end))
}
