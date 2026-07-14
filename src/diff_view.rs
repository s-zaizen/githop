use iced::alignment;
use iced::keyboard;
use iced::mouse;
use iced::time::{Duration, Instant};
use iced::widget::canvas::{self, Canvas};
use iced::{Color, Element, Length, Point, Rectangle, Size, Theme};

use crate::model::{DiffFile, FileId, HunkId, LineId, LineKind, ReviewState};
use crate::typography::CODE_FONT;

mod layout;
mod render;

pub use layout::{DiffMetrics, ROW_HEIGHT, max_scroll_x, max_scroll_y};

use layout::{
    CODE_X, GUTTER_WIDTH, NEW_LINE_X, OLD_LINE_X, PREFIX_X, drag_scroll_velocity, expand_tabs,
    row_at, row_text_clip, scroll_delta, selectable_span, target_at, visible_range,
};
use render::*;

// Canvas text is calibrated with the row height and horizontal metrics. Keep
// these roles explicit when the surrounding application type scale changes.
const CODE_TEXT_SIZE: f32 = 13.0;
const LINE_NUMBER_TEXT_SIZE: f32 = 12.0;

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

impl DragState {
    fn reset_for(&mut self, file_id: FileId, drag_epoch: u64) {
        let modifiers = self.modifiers;
        *self = Self {
            file_id: Some(file_id),
            drag_epoch,
            modifiers,
            ..Self::default()
        };
    }

    fn clear_active_drag(&mut self) {
        self.dragging = false;
        self.pointer = None;
        self.selectable_span = None;
        self.edge_velocity = 0.0;
        self.last_edge_tick = None;
    }

    fn is_active_for(&self, file_id: FileId, drag_epoch: u64) -> bool {
        self.dragging && self.file_id == Some(file_id) && self.drag_epoch == drag_epoch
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
            state.reset_for(self.file.id, self.drag_epoch);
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
                state.clear_active_drag();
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
                state.clear_active_drag();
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
                state.clear_active_drag();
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
                            expand_tabs(row.display_text().as_ref()),
                            Point::new(44.0, y + ROW_HEIGHT / 2.0),
                            HUNK_TEXT,
                            CODE_FONT,
                            CODE_TEXT_SIZE,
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
                let code_font = CODE_FONT;
                if let Some(clip) = row_text_clip(bounds, y, CODE_X - 8.0) {
                    frame.with_clip(clip, |code_frame| {
                        fill_text(
                            code_frame,
                            expand_tabs(row.display_text().as_ref()),
                            Point::new(CODE_X - scroll_x, y + ROW_HEIGHT / 2.0),
                            code_color,
                            code_font,
                            CODE_TEXT_SIZE,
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
                        CODE_FONT,
                        LINE_NUMBER_TEXT_SIZE,
                        alignment::Horizontal::Right,
                    );
                }
                if let Some(new) = row.new_line {
                    fill_text(
                        &mut frame,
                        new.to_string(),
                        Point::new(NEW_LINE_X, y + ROW_HEIGHT / 2.0),
                        MUTED,
                        CODE_FONT,
                        LINE_NUMBER_TEXT_SIZE,
                        alignment::Horizontal::Right,
                    );
                }
                fill_text(
                    &mut frame,
                    row.kind.prefix().to_string(),
                    Point::new(PREFIX_X, y + ROW_HEIGHT / 2.0),
                    code_color,
                    CODE_FONT,
                    CODE_TEXT_SIZE,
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
                        CODE_FONT,
                        CODE_TEXT_SIZE,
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

        if state.is_active_for(self.file.id, self.drag_epoch) {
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
        if state.is_active_for(self.file.id, self.drag_epoch) {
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

#[cfg(test)]
mod tests;
