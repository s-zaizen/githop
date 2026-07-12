use super::layout::{MAX_AUTO_SCROLL_PX_PER_SECOND, display_columns};
use super::*;
use crate::fixtures;

struct CanvasHarness<'a> {
    canvas: DiffCanvas<'a>,
    state: DragState,
    bounds: Rectangle,
}

impl<'a> CanvasHarness<'a> {
    fn new(
        file: &'a DiffFile,
        metrics: &'a DiffMetrics,
        review: &'a ReviewState,
        bounds: Rectangle,
    ) -> Self {
        Self {
            canvas: DiffCanvas {
                file,
                metrics,
                review,
                selected: None,
                focused: None,
                drag_epoch: 0,
                scroll_y: 0.0,
                scroll_x: 0.0,
            },
            state: DragState::default(),
            bounds,
        }
    }

    fn update(
        &mut self,
        event: &canvas::Event,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<DiffEvent>> {
        <DiffCanvas<'_> as canvas::Program<DiffEvent>>::update(
            &self.canvas,
            &mut self.state,
            event,
            self.bounds,
            cursor,
        )
    }

    fn interaction(&self, cursor: mouse::Cursor) -> mouse::Interaction {
        <DiffCanvas<'_> as canvas::Program<DiffEvent>>::mouse_interaction(
            &self.canvas,
            &self.state,
            self.bounds,
            cursor,
        )
    }
}

fn left_press() -> canvas::Event {
    canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
}

fn left_release() -> canvas::Event {
    canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
}

#[test]
fn virtualizes_large_files_to_the_visible_window() {
    let range = visible_range(ROW_HEIGHT * 240.0, ROW_HEIGHT * 24.0, 12_001);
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
    let bounds = Rectangle {
        x: 100.0,
        y: 50.0,
        width: 700.0,
        height: 300.0,
    };
    let mut harness = CanvasHarness::new(file, &metrics, &review, bounds);
    harness.canvas.scroll_x = 120.0;
    let press = left_press();
    let release = left_release();

    for (row_index, local_x) in [
        (1, GUTTER_WIDTH / 2.0),
        (3, OLD_LINE_X),
        (4, CODE_X + 160.0),
        (5, bounds.width - 2.0),
    ] {
        harness.state = DragState::default();
        let position = Point::new(
            bounds.x + local_x,
            bounds.y + ROW_HEIGHT * (row_index as f32 + 0.5),
        );
        assert_eq!(
            harness.interaction(mouse::Cursor::Available(position)),
            mouse::Interaction::Crosshair
        );
        let action = harness
            .update(&press, mouse::Cursor::Available(position))
            .expect("selectable row captures presses across its full width");

        assert!(matches!(
            action.into_inner().0,
            Some(DiffEvent::Begin { line_id, .. }) if line_id == file.rows[row_index].id
        ));
        assert_eq!(
            harness.interaction(mouse::Cursor::Available(position)),
            mouse::Interaction::Grabbing
        );

        let end = harness
            .update(&release, mouse::Cursor::Unavailable)
            .expect("release ends full-width selection");
        assert!(matches!(end.into_inner().0, Some(DiffEvent::End)));
    }
}

#[test]
fn full_width_selection_still_excludes_hunk_headers_and_empty_space() {
    let (snapshot, review) = fixtures::demo();
    let file = snapshot.file(FileId(0)).expect("fixture file");
    let metrics = DiffMetrics::new(file);
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(700.0, 600.0));
    let mut harness = CanvasHarness::new(file, &metrics, &review, bounds);
    let press = left_press();

    for position in [
        Point::new(CODE_X + 100.0, ROW_HEIGHT / 2.0),
        Point::new(CODE_X + 100.0, bounds.height - 1.0),
    ] {
        harness.state = DragState::default();
        assert!(
            harness
                .update(&press, mouse::Cursor::Available(position))
                .is_none()
        );
        assert_eq!(
            harness.interaction(mouse::Cursor::Available(position)),
            mouse::Interaction::default()
        );
    }
}

#[test]
fn canvas_captures_two_consecutive_drags_across_old_and_new_rows() {
    let (snapshot, review) = fixtures::demo();
    let file = snapshot.file(FileId(0)).expect("fixture file");
    let metrics = DiffMetrics::new(file);
    let bounds = Rectangle {
        x: 100.0,
        y: 50.0,
        width: 700.0,
        height: 300.0,
    };
    let mut harness = CanvasHarness::new(file, &metrics, &review, bounds);

    let press = left_press();
    let first_position = Point::new(bounds.x + CODE_X + 120.0, 50.0 + ROW_HEIGHT * 1.5);
    let first = harness
        .update(&press, mouse::Cursor::Available(first_position))
        .expect("first code-area press");
    let (message, _, status) = first.into_inner();
    assert!(
        matches!(message, Some(DiffEvent::Begin { line_id, .. }) if line_id == file.rows[1].id)
    );
    assert_eq!(status, iced::event::Status::Captured);

    let release = left_release();
    let first_end = harness
        .update(&release, mouse::Cursor::Unavailable)
        .expect("first release remains captured");
    assert!(matches!(first_end.into_inner().0, Some(DiffEvent::End)));
    assert!(!harness.state.dragging);

    let second_position = Point::new(bounds.x + OLD_LINE_X, 50.0 + ROW_HEIGHT * 3.5);
    let second = harness
        .update(&press, mouse::Cursor::Available(second_position))
        .expect("second line-number press");
    assert!(matches!(
        second.into_inner().0,
        Some(DiffEvent::Begin { line_id, .. }) if line_id == file.rows[3].id
    ));

    let added_position = Point::new(bounds.x + CODE_X + 200.0, 50.0 + ROW_HEIGHT * 5.5);
    let movement = canvas::Event::Mouse(mouse::Event::CursorMoved {
        position: added_position,
    });
    let second_move = harness
        .update(&movement, mouse::Cursor::Unavailable)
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

    let second_end = harness
        .update(&release, mouse::Cursor::Unavailable)
        .expect("second release remains captured");
    assert!(matches!(second_end.into_inner().0, Some(DiffEvent::End)));
    assert!(!harness.state.dragging);
}

#[test]
fn canvas_clamps_below_content_drag_to_the_last_selectable_row() {
    let (snapshot, review) = fixtures::demo();
    let file = snapshot.file(FileId(0)).expect("fixture file");
    let metrics = DiffMetrics::new(file);
    let bounds = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 700.0,
        height: 600.0,
    };
    let mut harness = CanvasHarness::new(file, &metrics, &review, bounds);
    let press = left_press();
    harness
        .update(
            &press,
            mouse::Cursor::Available(Point::new(10.0, ROW_HEIGHT * 12.5)),
        )
        .expect("start second hunk");

    let position = Point::new(10.0, bounds.height - 1.0);
    let movement = canvas::Event::Mouse(mouse::Event::CursorMoved { position });
    let action = harness
        .update(&movement, mouse::Cursor::Unavailable)
        .expect("captured move below content");

    assert!(matches!(
        action.into_inner().0,
        Some(DiffEvent::Drag {
            target: Some((_, _, line_id)),
            hit_hunk_boundary: false,
            ..
        }) if line_id == file.rows[18].id
    ));
    assert_eq!(harness.state.edge_velocity, 0.0);
}

#[test]
fn canvas_reports_hunk_boundaries_while_clamping_the_visual_range() {
    let (snapshot, review) = fixtures::demo();
    let file = snapshot.file(FileId(0)).expect("fixture file");
    let metrics = DiffMetrics::new(file);
    let bounds = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 700.0,
        height: 500.0,
    };
    let mut harness = CanvasHarness::new(file, &metrics, &review, bounds);
    let press = left_press();
    harness
        .update(
            &press,
            mouse::Cursor::Available(Point::new(10.0, ROW_HEIGHT * 3.5)),
        )
        .expect("start first hunk");

    let position = Point::new(10.0, ROW_HEIGHT * 12.5);
    let movement = canvas::Event::Mouse(mouse::Event::CursorMoved { position });
    let action = harness
        .update(&movement, mouse::Cursor::Unavailable)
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
    let bounds = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 700.0,
        height: 300.0,
    };
    let mut harness = CanvasHarness::new(file, &metrics, &review, bounds);
    let press = left_press();
    harness
        .update(
            &press,
            mouse::Cursor::Available(Point::new(10.0, ROW_HEIGHT * 1.5)),
        )
        .expect("start drag");
    assert!(harness.state.dragging);

    let unfocused = canvas::Event::Window(iced::window::Event::Unfocused);
    let action = harness
        .update(&unfocused, mouse::Cursor::Unavailable)
        .expect("focus loss ends drag");

    assert!(matches!(action.into_inner().0, Some(DiffEvent::End)));
    assert!(!harness.state.dragging);
}

#[test]
fn escape_cancels_the_canvas_drag_instead_of_only_ending_it() {
    let (snapshot, review) = fixtures::demo();
    let file = snapshot.file(FileId(0)).expect("fixture file");
    let metrics = DiffMetrics::new(file);
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(700.0, 300.0));
    let mut harness = CanvasHarness::new(file, &metrics, &review, bounds);
    harness.state = DragState {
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

    let action = harness
        .update(&escape, mouse::Cursor::Unavailable)
        .expect("escape is captured by the active drag");

    assert!(matches!(action.into_inner().0, Some(DiffEvent::Cancel)));
    assert!(!harness.state.dragging);
}

#[test]
fn canvas_drops_stale_drag_state_after_an_app_side_cancel() {
    let (snapshot, review) = fixtures::demo();
    let file = snapshot.file(FileId(0)).expect("fixture file");
    let metrics = DiffMetrics::new(file);
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(700.0, 300.0));
    let mut harness = CanvasHarness::new(file, &metrics, &review, bounds);
    harness.canvas.drag_epoch = 1;
    harness.state = DragState {
        file_id: Some(file.id),
        drag_epoch: 0,
        dragging: true,
        pointer: Some(Point::new(10.0, 10.0)),
        selectable_span: Some((1, 10)),
        edge_velocity: MAX_AUTO_SCROLL_PX_PER_SECOND,
        last_edge_tick: Some(Instant::now()),
        modifiers: keyboard::Modifiers::default(),
    };
    let position = Point::new(10.0, 10.0);
    let movement = canvas::Event::Mouse(mouse::Event::CursorMoved { position });

    let action = harness.update(&movement, mouse::Cursor::Available(position));

    assert!(action.is_none());
    assert!(!harness.state.dragging);
    assert_eq!(harness.state.edge_velocity, 0.0);
    assert_eq!(harness.state.selectable_span, None);
}
