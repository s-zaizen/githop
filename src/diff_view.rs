use std::collections::BTreeMap;

use iced::alignment;
use iced::keyboard;
use iced::mouse;
use iced::time::{Duration, Instant};
use iced::widget::canvas::{self, Canvas};
use iced::{Color, Element, Font, Length, Pixels, Point, Rectangle, Size, Theme};
use unicode_width::UnicodeWidthChar;

use crate::model::{DiffFile, FileId, HunkId, LineId, LineKind, ReviewState};

pub const ROW_HEIGHT: f32 = 25.0;
const GUTTER_WIDTH: f32 = 32.0;
const OLD_LINE_X: f32 = 72.0;
const NEW_LINE_X: f32 = 118.0;
const PREFIX_X: f32 = 140.0;
const CODE_X: f32 = 160.0;
const EDGE_ZONE: f32 = 40.0;
const MAX_AUTO_SCROLL_PX_PER_SECOND: f32 = 960.0;
const CHARACTER_WIDTH: f32 = 7.9;
const TAB_WIDTH: usize = 4;
const RIGHT_CLIP_INSET: f32 = 8.0;

const CANVAS: Color = Color::from_rgb8(15, 18, 23);
const SURFACE_HOVER: Color = Color::from_rgb8(31, 38, 48);
const BORDER: Color = Color::from_rgb8(47, 55, 67);
const MUTED: Color = Color::from_rgb8(145, 156, 171);
const TEXT: Color = Color::from_rgb8(212, 219, 229);
const ACCENT: Color = Color::from_rgb8(92, 145, 255);
const ACCENT_SOFT: Color = Color::from_rgb8(31, 50, 83);
const COMMENT: Color = Color::from_rgb8(176, 133, 255);
const ADDED_BG: Color = Color::from_rgb8(20, 43, 34);
const DELETED_BG: Color = Color::from_rgb8(49, 27, 33);
const HUNK_BG: Color = Color::from_rgb8(24, 36, 54);
const FOCUSED_BG: Color = Color::from_rgb8(43, 35, 62);
const ADDED_TEXT: Color = Color::from_rgb8(103, 210, 145);
const DELETED_TEXT: Color = Color::from_rgb8(244, 133, 148);
const HUNK_TEXT: Color = Color::from_rgb8(121, 178, 255);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DiffEvent {
    Begin {
        file_id: FileId,
        hunk_id: HunkId,
        line_id: LineId,
        viewport_height: f32,
    },
    Drag {
        target: Option<(FileId, HunkId, LineId)>,
        hit_hunk_boundary: bool,
        scroll_step: f32,
        viewport_height: f32,
    },
    End,
    Cancel,
    Scroll {
        x: f32,
        y: f32,
        viewport_height: f32,
        viewport_width: f32,
    },
}

#[derive(Debug, Default)]
struct DragState {
    file_id: Option<FileId>,
    drag_epoch: u64,
    dragging: bool,
    pointer: Option<Point>,
    selectable_span: Option<(usize, usize)>,
    edge_velocity: f32,
    last_edge_tick: Option<Instant>,
    modifiers: keyboard::Modifiers,
}

#[derive(Debug)]
pub struct DiffMetrics {
    content_width: f32,
    row_indices: BTreeMap<LineId, usize>,
}

impl DiffMetrics {
    pub fn new(file: &DiffFile) -> Self {
        let longest = file
            .rows
            .iter()
            .filter(|row| row.kind != LineKind::Hunk)
            .map(|row| display_columns(&row.text))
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

    fn row_index(&self, id: LineId) -> Option<usize> {
        self.row_indices.get(&id).copied()
    }
}

struct DiffCanvas<'a> {
    file: &'a DiffFile,
    metrics: &'a DiffMetrics,
    review: &'a ReviewState,
    selected: Option<(usize, usize)>,
    focused: Option<(usize, usize)>,
    drag_epoch: u64,
    scroll_y: f32,
    scroll_x: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ViewState {
    pub selected: Option<(usize, usize)>,
    pub focused: Option<(usize, usize)>,
    pub drag_epoch: u64,
    pub scroll_y: f32,
    pub scroll_x: f32,
}

pub fn view<'a>(
    file: &'a DiffFile,
    metrics: &'a DiffMetrics,
    review: &'a ReviewState,
    state: ViewState,
) -> Element<'a, DiffEvent> {
    Canvas::new(DiffCanvas {
        file,
        metrics,
        review,
        selected: state.selected,
        focused: state.focused,
        drag_epoch: state.drag_epoch,
        scroll_y: state.scroll_y,
        scroll_x: state.scroll_x,
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

pub fn max_scroll_y(file: &DiffFile, viewport_height: f32) -> f32 {
    (file.rows.len() as f32 * ROW_HEIGHT - viewport_height.max(0.0)).max(0.0)
}

pub fn max_scroll_x(metrics: &DiffMetrics, viewport_width: f32) -> f32 {
    (metrics.content_width - viewport_width.max(0.0)).max(0.0)
}

fn display_columns(text: &str) -> usize {
    text.chars().fold(0, |columns, character| {
        if character == '\t' {
            columns + (TAB_WIDTH - columns % TAB_WIDTH)
        } else {
            columns + UnicodeWidthChar::width(character).unwrap_or(0)
        }
    })
}

fn expand_tabs(text: &str) -> String {
    let mut expanded = String::with_capacity(text.len());
    let mut columns = 0;
    for character in text.chars() {
        if character == '\t' {
            let spaces = TAB_WIDTH - columns % TAB_WIDTH;
            expanded.extend(std::iter::repeat_n(' ', spaces));
            columns += spaces;
        } else {
            expanded.push(character);
            columns += UnicodeWidthChar::width(character).unwrap_or(0);
        }
    }
    expanded
}

fn row_text_clip(bounds: Rectangle, y: f32, left: f32) -> Option<Rectangle> {
    Rectangle {
        x: left,
        y,
        width: (bounds.width - RIGHT_CLIP_INSET - left).max(0.0),
        height: ROW_HEIGHT,
    }
    .intersection(&Rectangle::new(Point::ORIGIN, bounds.size()))
}

fn visible_range(scroll_y: f32, height: f32, row_count: usize) -> std::ops::Range<usize> {
    if row_count == 0 || height <= 0.0 {
        return 0..0;
    }
    let start = (scroll_y.max(0.0) / ROW_HEIGHT).floor() as usize;
    let end = ((scroll_y.max(0.0) + height) / ROW_HEIGHT).ceil() as usize + 1;
    start.min(row_count)..end.min(row_count)
}

fn row_at(file: &DiffFile, scroll_y: f32, local_y: f32) -> Option<usize> {
    if local_y < 0.0 {
        return None;
    }
    let row = ((scroll_y + local_y) / ROW_HEIGHT).floor() as usize;
    (row < file.rows.len()).then_some(row)
}

fn target_at(file: &DiffFile, scroll_y: f32, local_y: f32) -> Option<(FileId, HunkId, LineId)> {
    let row = &file.rows[row_at(file, scroll_y, local_y)?];
    (row.kind != LineKind::Hunk).then_some((file.id, row.hunk_id, row.id))
}

fn drag_scroll_velocity(local_y: f32, height: f32) -> f32 {
    if local_y < EDGE_ZONE {
        -((EDGE_ZONE - local_y) / EDGE_ZONE).clamp(0.0, 1.0) * MAX_AUTO_SCROLL_PX_PER_SECOND
    } else if local_y > height - EDGE_ZONE {
        ((local_y - (height - EDGE_ZONE)) / EDGE_ZONE).clamp(0.0, 1.0)
            * MAX_AUTO_SCROLL_PX_PER_SECOND
    } else {
        0.0
    }
}

fn scroll_delta(delta: mouse::ScrollDelta, shift: bool) -> (f32, f32) {
    let (x, y) = match delta {
        mouse::ScrollDelta::Lines { x, y } => (-x * ROW_HEIGHT * 3.0, -y * ROW_HEIGHT * 3.0),
        mouse::ScrollDelta::Pixels { x, y } => (-x, -y),
    };

    if shift { (x + y, 0.0) } else { (x, y) }
}

fn selectable_span(file: &DiffFile, row_index: usize) -> Option<(usize, usize)> {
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

impl DiffCanvas<'_> {
    fn effective_scroll_y(&self, bounds: Rectangle) -> f32 {
        self.scroll_y
            .clamp(0.0, max_scroll_y(self.file, bounds.height))
    }

    fn drag_event(
        &self,
        state: &mut DragState,
        pointer: Point,
        bounds: Rectangle,
        now: Instant,
    ) -> DiffEvent {
        let local_y = (pointer.y - bounds.y).clamp(0.0, (bounds.height - 0.01).max(0.0));
        state.edge_velocity = drag_scroll_velocity(local_y, bounds.height);
        let elapsed = state
            .last_edge_tick
            .replace(now)
            .map(|last| now.saturating_duration_since(last))
            .unwrap_or_default()
            .min(Duration::from_millis(50));
        let current_scroll = self.effective_scroll_y(bounds);
        let requested_scroll = state.edge_velocity * elapsed.as_secs_f32();
        let predicted_scroll =
            (current_scroll + requested_scroll).clamp(0.0, max_scroll_y(self.file, bounds.height));
        let scroll_step = predicted_scroll - current_scroll;
        if requested_scroll != 0.0 && scroll_step.abs() <= f32::EPSILON {
            state.edge_velocity = 0.0;
        }
        let raw_row = row_at(self.file, predicted_scroll, local_y).or_else(|| {
            (!self.file.rows.is_empty()
                && predicted_scroll + local_y >= self.file.rows.len() as f32 * ROW_HEIGHT)
                .then_some(self.file.rows.len() - 1)
        });
        let hit_hunk_boundary = raw_row.is_some_and(|row| {
            state
                .selectable_span
                .is_some_and(|(start, end)| !(start..=end).contains(&row))
        });
        let target = raw_row
            .and_then(|row| {
                state
                    .selectable_span
                    .map(|(start, end)| row.clamp(start, end))
            })
            .map(|row| {
                let row = &self.file.rows[row];
                (self.file.id, row.hunk_id, row.id)
            });
        DiffEvent::Drag {
            target,
            hit_hunk_boundary,
            scroll_step,
            viewport_height: bounds.height,
        }
    }
}

impl canvas::Program<DiffEvent> for DiffCanvas<'_> {
    type State = DragState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<DiffEvent>> {
        if state.file_id != Some(self.file.id) || state.drag_epoch != self.drag_epoch {
            let modifiers = state.modifiers;
            *state = DragState {
                file_id: Some(self.file.id),
                drag_epoch: self.drag_epoch,
                modifiers,
                ..DragState::default()
            };
        }

        match event {
            canvas::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                None
            }
            canvas::Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                modifiers,
                ..
            }) if state.dragging => {
                state.dragging = false;
                state.pointer = None;
                state.selectable_span = None;
                state.edge_velocity = 0.0;
                state.last_edge_tick = None;
                state.modifiers = *modifiers;
                Some(canvas::Action::publish(DiffEvent::Cancel).and_capture())
            }
            canvas::Event::Keyboard(
                keyboard::Event::KeyPressed { modifiers, .. }
                | keyboard::Event::KeyReleased { modifiers, .. },
            ) => {
                state.modifiers = *modifiers;
                None
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let local = cursor.position_in(bounds)?;
                let (file_id, hunk_id, line_id) =
                    target_at(self.file, self.effective_scroll_y(bounds), local.y)?;
                let row = self.file.row_index(line_id)?;
                state.file_id = Some(self.file.id);
                state.dragging = true;
                state.pointer = cursor.position();
                state.selectable_span = selectable_span(self.file, row);
                state.edge_velocity = drag_scroll_velocity(local.y, bounds.height);
                state.last_edge_tick = Some(Instant::now());
                Some(
                    canvas::Action::publish(DiffEvent::Begin {
                        file_id,
                        hunk_id,
                        line_id,
                        viewport_height: bounds.height,
                    })
                    .and_capture(),
                )
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                state.pointer = Some(*position);
                state.dragging.then(|| {
                    let event = self.drag_event(state, *position, bounds, Instant::now());
                    canvas::Action::publish(event).and_capture()
                })
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.dragging =>
            {
                state.dragging = false;
                state.pointer = None;
                state.selectable_span = None;
                state.edge_velocity = 0.0;
                state.last_edge_tick = None;
                Some(canvas::Action::publish(DiffEvent::End).and_capture())
            }
            canvas::Event::Mouse(mouse::Event::WheelScrolled { delta })
                if cursor.is_over(bounds) && !state.dragging =>
            {
                let (x, y) = scroll_delta(*delta, state.modifiers.shift());
                Some(
                    canvas::Action::publish(DiffEvent::Scroll {
                        x,
                        y,
                        viewport_height: bounds.height,
                        viewport_width: bounds.width,
                    })
                    .and_capture(),
                )
            }
            canvas::Event::Window(iced::window::Event::Unfocused) if state.dragging => {
                state.dragging = false;
                state.pointer = None;
                state.selectable_span = None;
                state.edge_velocity = 0.0;
                state.last_edge_tick = None;
                Some(canvas::Action::publish(DiffEvent::End).and_capture())
            }
            canvas::Event::Window(iced::window::Event::RedrawRequested(now))
                if state.dragging && state.edge_velocity != 0.0 =>
            {
                let pointer = state.pointer?;
                let event = self.drag_event(state, pointer, bounds, *now);
                Some(canvas::Action::publish(event).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), CANVAS);

        let scroll_y = self.effective_scroll_y(bounds);
        let scroll_x = self
            .scroll_x
            .clamp(0.0, max_scroll_x(self.metrics, bounds.width));
        let hover = cursor
            .position_in(bounds)
            .and_then(|position| row_at(self.file, scroll_y, position.y));
        let comment_markers = comment_markers(self.file, self.metrics, self.review);

        for row_index in visible_range(scroll_y, bounds.height, self.file.rows.len()) {
            let row = &self.file.rows[row_index];
            let y = row_index as f32 * ROW_HEIGHT - scroll_y;
            let selected = self
                .selected
                .is_some_and(|(start, end)| (start..=end).contains(&row_index));
            let focused = self
                .focused
                .is_some_and(|(start, end)| (start..=end).contains(&row_index));
            let background = if selected {
                ACCENT_SOFT
            } else if focused {
                FOCUSED_BG
            } else {
                match row.kind {
                    LineKind::Hunk => HUNK_BG,
                    LineKind::Added => ADDED_BG,
                    LineKind::Deleted => DELETED_BG,
                    LineKind::Context if hover == Some(row_index) => SURFACE_HOVER,
                    LineKind::Context => CANVAS,
                }
            };
            frame.fill_rectangle(
                Point::new(0.0, y),
                Size::new(bounds.width, ROW_HEIGHT),
                background,
            );

            if row.kind == LineKind::Hunk {
                if let Some(clip) = row_text_clip(bounds, y, GUTTER_WIDTH + 1.0) {
                    frame.with_clip(clip, |hunk_frame| {
                        fill_text(
                            hunk_frame,
                            expand_tabs(&row.text),
                            Point::new(44.0, y + ROW_HEIGHT / 2.0),
                            HUNK_TEXT,
                            Font::MONOSPACE,
                            13.0,
                            alignment::Horizontal::Left,
                        );
                    });
                }
            } else {
                let code_color = match row.kind {
                    LineKind::Added => ADDED_TEXT,
                    LineKind::Deleted => DELETED_TEXT,
                    LineKind::Context => TEXT,
                    LineKind::Hunk => HUNK_TEXT,
                };
                let code_font = Font::MONOSPACE;
                if let Some(clip) = row_text_clip(bounds, y, CODE_X - 8.0) {
                    frame.with_clip(clip, |code_frame| {
                        fill_text(
                            code_frame,
                            expand_tabs(&row.text),
                            Point::new(CODE_X - scroll_x, y + ROW_HEIGHT / 2.0),
                            code_color,
                            code_font,
                            13.0,
                            alignment::Horizontal::Left,
                        );
                    });
                }

                if let Some(old) = row.old_line {
                    fill_text(
                        &mut frame,
                        old.to_string(),
                        Point::new(OLD_LINE_X, y + ROW_HEIGHT / 2.0),
                        MUTED,
                        Font::MONOSPACE,
                        12.0,
                        alignment::Horizontal::Right,
                    );
                }
                if let Some(new) = row.new_line {
                    fill_text(
                        &mut frame,
                        new.to_string(),
                        Point::new(NEW_LINE_X, y + ROW_HEIGHT / 2.0),
                        MUTED,
                        Font::MONOSPACE,
                        12.0,
                        alignment::Horizontal::Right,
                    );
                }
                fill_text(
                    &mut frame,
                    row.kind.prefix().to_string(),
                    Point::new(PREFIX_X, y + ROW_HEIGHT / 2.0),
                    code_color,
                    Font::MONOSPACE,
                    13.0,
                    alignment::Horizontal::Center,
                );

                let marker = selection_marker(self.selected, row_index)
                    .or_else(|| (hover == Some(row_index)).then_some("+"));
                if let Some(marker) = marker {
                    fill_text(
                        &mut frame,
                        marker.to_owned(),
                        Point::new(GUTTER_WIDTH / 2.0, y + ROW_HEIGHT / 2.0),
                        if selected { ACCENT } else { MUTED },
                        Font::MONOSPACE,
                        13.0,
                        alignment::Horizontal::Center,
                    );
                }

                let saved = comment_markers.get(&row_index).copied().unwrap_or(0);
                if saved > 0 {
                    frame.fill(
                        &canvas::Path::circle(Point::new(27.0, y + ROW_HEIGHT / 2.0), 3.0),
                        COMMENT,
                    );
                }
            }

            frame.fill_rectangle(
                Point::new(0.0, y + ROW_HEIGHT - 1.0),
                Size::new(bounds.width, 1.0),
                Color::from_rgba8(47, 55, 67, 0.35),
            );
        }

        frame.fill_rectangle(
            Point::new(GUTTER_WIDTH, 0.0),
            Size::new(1.0, bounds.height),
            BORDER,
        );
        frame.fill_rectangle(
            Point::new(CODE_X - 8.0, 0.0),
            Size::new(1.0, bounds.height),
            BORDER,
        );

        draw_scrollbar(&mut frame, self.file.rows.len(), scroll_y, bounds);
        draw_horizontal_scrollbar(&mut frame, self.metrics.content_width, scroll_x, bounds);

        if state.drag_epoch == self.drag_epoch
            && state.dragging
            && state.file_id == Some(self.file.id)
        {
            frame.fill_rectangle(Point::new(0.0, 0.0), Size::new(2.0, bounds.height), ACCENT);
        }

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.drag_epoch == self.drag_epoch
            && state.dragging
            && state.file_id == Some(self.file.id)
        {
            mouse::Interaction::Grabbing
        } else if cursor.position_in(bounds).is_some_and(|position| {
            target_at(self.file, self.effective_scroll_y(bounds), position.y).is_some()
        }) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
}

fn fill_text(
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

fn selection_marker(bounds: Option<(usize, usize)>, row: usize) -> Option<&'static str> {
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

fn comment_markers(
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
                row.hunk_id == comment.anchor.hunk_id && row.kind != LineKind::Hunk
            })
        });
        if endpoints_are_valid {
            *markers.entry(start).or_insert(0) += 1;
        }
    }
    markers
}

fn draw_scrollbar(frame: &mut canvas::Frame, row_count: usize, scroll_y: f32, bounds: Rectangle) {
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

fn draw_horizontal_scrollbar(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn virtualizes_large_files_to_the_visible_window() {
        let range = visible_range(6_000.0, 600.0, 12_001);
        assert!(range.len() <= 26);
        assert_eq!(range.start, 240);
    }

    #[test]
    fn resolves_rows_after_scrolling() {
        let (snapshot, _) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        assert_eq!(row_at(file, ROW_HEIGHT * 3.0, 1.0), Some(3));
        assert_eq!(
            target_at(file, ROW_HEIGHT * 3.0, 1.0),
            Some((file.id, file.rows[3].hunk_id, file.rows[3].id))
        );
    }

    #[test]
    fn auto_scrolls_only_inside_edge_zones() {
        assert!(drag_scroll_velocity(1.0, 500.0) < 0.0);
        assert_eq!(drag_scroll_velocity(250.0, 500.0), 0.0);
        assert!(drag_scroll_velocity(499.0, 500.0) > 0.0);
    }

    #[test]
    fn shift_wheel_converts_vertical_motion_to_horizontal_motion() {
        let vertical = mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 };
        assert_eq!(scroll_delta(vertical, false), (0.0, ROW_HEIGHT * 3.0));
        assert_eq!(scroll_delta(vertical, true), (ROW_HEIGHT * 3.0, 0.0));
    }

    #[test]
    fn width_measurement_handles_tabs_and_wide_glyphs() {
        assert_eq!(display_columns("abc"), 3);
        assert_eq!(display_columns("a\tb"), 5);
        assert_eq!(expand_tabs("a\tb"), "a   b");
        assert_eq!(display_columns("日本"), 4);
        assert_eq!(display_columns("🙂"), 2);
    }

    #[test]
    fn hunk_labels_do_not_create_unreachable_horizontal_scroll() {
        let (snapshot, _) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let baseline = DiffMetrics::new(file).content_width;
        let mut long_hunk = file.clone();
        long_hunk.rows[0].text = format!("@@ {} @@", "very_long_scope".repeat(500));

        assert_eq!(DiffMetrics::new(&long_hunk).content_width, baseline);
    }

    #[test]
    fn row_text_clips_never_escape_the_canvas_viewport() {
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(400.0, 100.0));
        let top = row_text_clip(bounds, -10.0, CODE_X - 8.0).expect("partial top row");
        assert_eq!(top.y, 0.0);
        assert_eq!(top.height, ROW_HEIGHT - 10.0);
        assert!(top.is_within(&bounds));

        let bottom = row_text_clip(bounds, 90.0, CODE_X - 8.0).expect("partial bottom row");
        assert_eq!(bottom.height, 10.0);
        assert!(bottom.is_within(&bounds));
        assert!(row_text_clip(bounds, 100.0, CODE_X - 8.0).is_none());
    }

    #[test]
    fn selectable_ranges_are_clamped_to_the_origin_hunk() {
        let (snapshot, _) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        assert_eq!(selectable_span(file, 3), Some((1, 10)));
        assert_eq!(selectable_span(file, 12), Some((12, 18)));
        assert_eq!(selectable_span(file, 11), None);
    }

    #[test]
    fn comment_markers_use_the_visual_top_of_reverse_ranges() {
        let (snapshot, mut review) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let reverse = crate::model::LineRange {
            file_id: file.id,
            hunk_id: file.rows[3].hunk_id,
            start: file.rows[5].id,
            end: file.rows[3].id,
        };
        review
            .add_comment(reverse, "reverse range")
            .expect("comment is added");

        let metrics = DiffMetrics::new(file);
        let markers = comment_markers(file, &metrics, &review);
        assert_eq!(markers.get(&3), Some(&1));
        assert_eq!(markers.get(&5), None);
    }

    #[test]
    fn marks_forward_and_reverse_visual_ranges_identically() {
        assert_eq!(selection_marker(Some((3, 6)), 3), Some("┌"));
        assert_eq!(selection_marker(Some((3, 6)), 5), Some("│"));
        assert_eq!(selection_marker(Some((3, 6)), 6), Some("└"));
        assert_eq!(selection_marker(Some((4, 4)), 4), Some("●"));
    }

    #[test]
    fn canvas_starts_selection_from_any_horizontal_position_on_a_diff_line() {
        let (snapshot, review) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let metrics = DiffMetrics::new(file);
        let canvas = DiffCanvas {
            file,
            metrics: &metrics,
            review: &review,
            selected: None,
            focused: None,
            drag_epoch: 0,
            scroll_y: 0.0,
            scroll_x: 120.0,
        };
        let bounds = Rectangle {
            x: 100.0,
            y: 50.0,
            width: 700.0,
            height: 300.0,
        };
        let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

        for (row_index, local_x) in [
            (1, GUTTER_WIDTH / 2.0),
            (3, OLD_LINE_X),
            (4, CODE_X + 160.0),
            (5, bounds.width - 2.0),
        ] {
            let mut state = DragState::default();
            let position = Point::new(
                bounds.x + local_x,
                bounds.y + ROW_HEIGHT * (row_index as f32 + 0.5),
            );
            assert_eq!(
                <DiffCanvas<'_> as canvas::Program<DiffEvent>>::mouse_interaction(
                    &canvas,
                    &state,
                    bounds,
                    mouse::Cursor::Available(position),
                ),
                mouse::Interaction::Crosshair
            );
            let action = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
                &canvas,
                &mut state,
                &press,
                bounds,
                mouse::Cursor::Available(position),
            )
            .expect("selectable row captures presses across its full width");

            assert!(matches!(
                action.into_inner().0,
                Some(DiffEvent::Begin { line_id, .. }) if line_id == file.rows[row_index].id
            ));
            assert_eq!(
                <DiffCanvas<'_> as canvas::Program<DiffEvent>>::mouse_interaction(
                    &canvas,
                    &state,
                    bounds,
                    mouse::Cursor::Available(position),
                ),
                mouse::Interaction::Grabbing
            );

            let end = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
                &canvas,
                &mut state,
                &release,
                bounds,
                mouse::Cursor::Unavailable,
            )
            .expect("release ends full-width selection");
            assert!(matches!(end.into_inner().0, Some(DiffEvent::End)));
        }
    }

    #[test]
    fn full_width_selection_still_excludes_hunk_headers_and_empty_space() {
        let (snapshot, review) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let metrics = DiffMetrics::new(file);
        let canvas = DiffCanvas {
            file,
            metrics: &metrics,
            review: &review,
            selected: None,
            focused: None,
            drag_epoch: 0,
            scroll_y: 0.0,
            scroll_x: 0.0,
        };
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(700.0, 600.0));
        let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));

        for position in [
            Point::new(CODE_X + 100.0, ROW_HEIGHT / 2.0),
            Point::new(CODE_X + 100.0, bounds.height - 1.0),
        ] {
            let mut state = DragState::default();
            assert!(
                <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
                    &canvas,
                    &mut state,
                    &press,
                    bounds,
                    mouse::Cursor::Available(position),
                )
                .is_none()
            );
            assert_eq!(
                <DiffCanvas<'_> as canvas::Program<DiffEvent>>::mouse_interaction(
                    &canvas,
                    &state,
                    bounds,
                    mouse::Cursor::Available(position),
                ),
                mouse::Interaction::default()
            );
        }
    }

    #[test]
    fn canvas_captures_two_consecutive_drags_across_old_and_new_rows() {
        let (snapshot, review) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let metrics = DiffMetrics::new(file);
        let canvas = DiffCanvas {
            file,
            metrics: &metrics,
            review: &review,
            selected: None,
            focused: None,
            drag_epoch: 0,
            scroll_y: 0.0,
            scroll_x: 0.0,
        };
        let mut state = DragState::default();
        let bounds = Rectangle {
            x: 100.0,
            y: 50.0,
            width: 700.0,
            height: 300.0,
        };

        let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let first_position = Point::new(bounds.x + CODE_X + 120.0, 50.0 + ROW_HEIGHT * 1.5);
        let first = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &press,
            bounds,
            mouse::Cursor::Available(first_position),
        )
        .expect("first code-area press");
        let (message, _, status) = first.into_inner();
        assert!(
            matches!(message, Some(DiffEvent::Begin { line_id, .. }) if line_id == file.rows[1].id)
        );
        assert_eq!(status, iced::event::Status::Captured);

        let release = canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let first_end = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &release,
            bounds,
            mouse::Cursor::Unavailable,
        )
        .expect("first release remains captured");
        assert!(matches!(first_end.into_inner().0, Some(DiffEvent::End)));
        assert!(!state.dragging);

        let second_position = Point::new(bounds.x + OLD_LINE_X, 50.0 + ROW_HEIGHT * 3.5);
        let second = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &press,
            bounds,
            mouse::Cursor::Available(second_position),
        )
        .expect("second line-number press");
        assert!(matches!(
            second.into_inner().0,
            Some(DiffEvent::Begin { line_id, .. }) if line_id == file.rows[3].id
        ));

        let added_position = Point::new(bounds.x + CODE_X + 200.0, 50.0 + ROW_HEIGHT * 5.5);
        let movement = canvas::Event::Mouse(mouse::Event::CursorMoved {
            position: added_position,
        });
        let second_move = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &movement,
            bounds,
            mouse::Cursor::Unavailable,
        )
        .expect("captured move can leave the original row");
        let (message, _, status) = second_move.into_inner();
        assert!(matches!(
            message,
            Some(DiffEvent::Drag {
                target: Some((_, _, line_id)),
                ..
            }) if line_id == file.rows[5].id
        ));
        assert_eq!(status, iced::event::Status::Captured);

        let second_end = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &release,
            bounds,
            mouse::Cursor::Unavailable,
        )
        .expect("second release remains captured");
        assert!(matches!(second_end.into_inner().0, Some(DiffEvent::End)));
        assert!(!state.dragging);
    }

    #[test]
    fn canvas_clamps_below_content_drag_to_the_last_selectable_row() {
        let (snapshot, review) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let metrics = DiffMetrics::new(file);
        let canvas = DiffCanvas {
            file,
            metrics: &metrics,
            review: &review,
            selected: None,
            focused: None,
            drag_epoch: 0,
            scroll_y: 0.0,
            scroll_x: 0.0,
        };
        let bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: 700.0,
            height: 600.0,
        };
        let mut state = DragState::default();
        let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &press,
            bounds,
            mouse::Cursor::Available(Point::new(10.0, ROW_HEIGHT * 12.5)),
        )
        .expect("start second hunk");

        let position = Point::new(10.0, bounds.height - 1.0);
        let movement = canvas::Event::Mouse(mouse::Event::CursorMoved { position });
        let action = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &movement,
            bounds,
            mouse::Cursor::Unavailable,
        )
        .expect("captured move below content");

        assert!(matches!(
            action.into_inner().0,
            Some(DiffEvent::Drag {
                target: Some((_, _, line_id)),
                hit_hunk_boundary: false,
                ..
            }) if line_id == file.rows[18].id
        ));
        assert_eq!(state.edge_velocity, 0.0);
    }

    #[test]
    fn canvas_reports_hunk_boundaries_while_clamping_the_visual_range() {
        let (snapshot, review) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let metrics = DiffMetrics::new(file);
        let canvas = DiffCanvas {
            file,
            metrics: &metrics,
            review: &review,
            selected: None,
            focused: None,
            drag_epoch: 0,
            scroll_y: 0.0,
            scroll_x: 0.0,
        };
        let bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: 700.0,
            height: 500.0,
        };
        let mut state = DragState::default();
        let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &press,
            bounds,
            mouse::Cursor::Available(Point::new(10.0, ROW_HEIGHT * 3.5)),
        )
        .expect("start first hunk");

        let position = Point::new(10.0, ROW_HEIGHT * 12.5);
        let movement = canvas::Event::Mouse(mouse::Event::CursorMoved { position });
        let action = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &movement,
            bounds,
            mouse::Cursor::Unavailable,
        )
        .expect("captured move into next hunk");

        assert!(matches!(
            action.into_inner().0,
            Some(DiffEvent::Drag {
                target: Some((_, _, line_id)),
                hit_hunk_boundary: true,
                ..
            }) if line_id == file.rows[10].id
        ));
    }

    #[test]
    fn canvas_ends_an_active_drag_when_the_window_loses_focus() {
        let (snapshot, review) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let metrics = DiffMetrics::new(file);
        let canvas = DiffCanvas {
            file,
            metrics: &metrics,
            review: &review,
            selected: None,
            focused: None,
            drag_epoch: 0,
            scroll_y: 0.0,
            scroll_x: 0.0,
        };
        let bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: 700.0,
            height: 300.0,
        };
        let mut state = DragState::default();
        let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &press,
            bounds,
            mouse::Cursor::Available(Point::new(10.0, ROW_HEIGHT * 1.5)),
        )
        .expect("start drag");
        assert!(state.dragging);

        let unfocused = canvas::Event::Window(iced::window::Event::Unfocused);
        let action = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &unfocused,
            bounds,
            mouse::Cursor::Unavailable,
        )
        .expect("focus loss ends drag");

        assert!(matches!(action.into_inner().0, Some(DiffEvent::End)));
        assert!(!state.dragging);
    }

    #[test]
    fn escape_cancels_the_canvas_drag_instead_of_only_ending_it() {
        let (snapshot, review) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let metrics = DiffMetrics::new(file);
        let canvas = DiffCanvas {
            file,
            metrics: &metrics,
            review: &review,
            selected: None,
            focused: None,
            drag_epoch: 0,
            scroll_y: 0.0,
            scroll_x: 0.0,
        };
        let mut state = DragState {
            file_id: Some(file.id),
            drag_epoch: 0,
            dragging: true,
            pointer: Some(Point::new(10.0, 10.0)),
            selectable_span: Some((1, 10)),
            edge_velocity: 0.0,
            last_edge_tick: Some(Instant::now()),
            modifiers: keyboard::Modifiers::default(),
        };
        let escape = canvas::Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            modified_key: keyboard::Key::Named(keyboard::key::Named::Escape),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::default(),
            text: None,
            repeat: false,
        });
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(700.0, 300.0));

        let action = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &escape,
            bounds,
            mouse::Cursor::Unavailable,
        )
        .expect("escape is captured by the active drag");

        assert!(matches!(action.into_inner().0, Some(DiffEvent::Cancel)));
        assert!(!state.dragging);
    }

    #[test]
    fn canvas_drops_stale_drag_state_after_an_app_side_cancel() {
        let (snapshot, review) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let metrics = DiffMetrics::new(file);
        let canvas = DiffCanvas {
            file,
            metrics: &metrics,
            review: &review,
            selected: None,
            focused: None,
            drag_epoch: 1,
            scroll_y: 0.0,
            scroll_x: 0.0,
        };
        let mut state = DragState {
            file_id: Some(file.id),
            drag_epoch: 0,
            dragging: true,
            pointer: Some(Point::new(10.0, 10.0)),
            selectable_span: Some((1, 10)),
            edge_velocity: MAX_AUTO_SCROLL_PX_PER_SECOND,
            last_edge_tick: Some(Instant::now()),
            modifiers: keyboard::Modifiers::default(),
        };
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(700.0, 300.0));
        let position = Point::new(10.0, 10.0);
        let movement = canvas::Event::Mouse(mouse::Event::CursorMoved { position });

        let action = <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &canvas,
            &mut state,
            &movement,
            bounds,
            mouse::Cursor::Available(position),
        );

        assert!(action.is_none());
        assert!(!state.dragging);
        assert_eq!(state.edge_velocity, 0.0);
        assert_eq!(state.selectable_span, None);
    }
}
