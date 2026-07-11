use super::*;

fn app() -> GithopApp {
    GithopApp::boot().0
}

fn target(session: &ReviewSession, file_id: FileId, row: usize) -> LineRange {
    let file = session.file(file_id).expect("fixture file exists");
    let row = &file.rows[row];
    LineRange::single(file_id, row.hunk_id, row.id)
}

fn dispatch(app: &mut GithopApp, message: Message) {
    drop(app.update(message));
}

#[test]
fn diff_begin_discards_unsaved_draft_without_touching_saved_comments() {
    let mut app = app();
    let saved = app.session.comments().to_vec();
    assert!(app.edit_comment(saved[0].id));
    app.draft.replace_body("unsaved feedback");
    let next = target(&app.session, FileId(0), 4);

    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Begin {
            file_id: next.file_id,
            hunk_id: next.hunk_id,
            line_id: next.start,
            viewport_height: 500.0,
        }),
    );

    assert_eq!(app.draft.anchor(), Some(next));
    assert_eq!(app.draft.body().as_deref(), Some(""));
    assert_eq!(app.draft.editing_comment(), None);
    assert_eq!(app.session.comments().len(), saved.len());
    assert_eq!(app.toast.message(), Some("Previous draft discarded"));
}

#[test]
fn a_second_drag_replaces_the_first_and_selects_a_mixed_visual_range() {
    let mut app = app();
    let first_start = target(&app.session, FileId(0), 1);
    let first_end = target(&app.session, FileId(0), 2);
    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Begin {
            file_id: first_start.file_id,
            hunk_id: first_start.hunk_id,
            line_id: first_start.start,
            viewport_height: 500.0,
        }),
    );
    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Drag {
            target: Some((first_end.file_id, first_end.hunk_id, first_end.end)),
            hit_hunk_boundary: false,
            scroll_step: 0.0,
            viewport_height: 500.0,
        }),
    );
    dispatch(&mut app, Message::Diff(DiffEvent::End));

    let mixed_start = target(&app.session, FileId(0), 3);
    let mixed_end = target(&app.session, FileId(0), 5);
    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Begin {
            file_id: mixed_start.file_id,
            hunk_id: mixed_start.hunk_id,
            line_id: mixed_start.start,
            viewport_height: 500.0,
        }),
    );
    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Drag {
            target: Some((mixed_end.file_id, mixed_end.hunk_id, mixed_end.end)),
            hit_hunk_boundary: false,
            scroll_step: 0.0,
            viewport_height: 500.0,
        }),
    );
    dispatch(&mut app, Message::Diff(DiffEvent::End));

    let range = app.draft.anchor().expect("second range");
    assert_eq!((range.start, range.end), (mixed_start.start, mixed_end.end));
    assert_eq!(
        app.session
            .file(range.file_id)
            .and_then(|file| file.normalized_bounds(range)),
        Some((3, 5))
    );
    assert!(!app.diff_pane.is_drag_active());
}

#[test]
fn crossing_a_hunk_clamps_the_range_and_explains_how_to_continue() {
    let mut app = app();
    let start = target(&app.session, FileId(0), 3);
    let first_hunk_end = target(&app.session, FileId(0), 10);
    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Begin {
            file_id: start.file_id,
            hunk_id: start.hunk_id,
            line_id: start.start,
            viewport_height: 500.0,
        }),
    );
    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Drag {
            target: Some((
                first_hunk_end.file_id,
                first_hunk_end.hunk_id,
                first_hunk_end.end,
            )),
            hit_hunk_boundary: true,
            scroll_step: 0.0,
            viewport_height: 500.0,
        }),
    );

    assert_eq!(
        app.draft.anchor().map(|range| (range.start, range.end)),
        Some((start.start, first_hunk_end.end))
    );
    assert_eq!(
        app.toast.message(),
        Some("Start a new selection in the next diff hunk")
    );
}

#[test]
fn cancelled_drags_ignore_late_auto_scroll_messages() {
    let mut app = app();
    let start = target(&app.session, FileId(0), 3);
    let epoch_before = app.diff_pane.drag_epoch();
    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Begin {
            file_id: start.file_id,
            hunk_id: start.hunk_id,
            line_id: start.start,
            viewport_height: 100.0,
        }),
    );
    dispatch(&mut app, Message::Diff(DiffEvent::Cancel));
    let scroll_before = app.diff_pane.scroll_offsets().1;
    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Drag {
            target: None,
            hit_hunk_boundary: false,
            scroll_step: 100.0,
            viewport_height: 100.0,
        }),
    );

    assert!(!app.diff_pane.is_drag_active());
    assert_eq!(app.diff_pane.drag_epoch(), epoch_before.wrapping_add(1));
    assert_eq!(app.draft.anchor(), None);
    assert_eq!(app.diff_pane.scroll_offsets().1, scroll_before);
}

#[test]
fn saves_new_comments_and_edits_existing_comments() {
    let mut app = app();
    let original_count = app.session.comments().len();
    let anchor = target(&app.session, FileId(1), 2);
    app.draft.start_new(anchor);
    app.draft.replace_body("  add a regression test  ");
    dispatch(&mut app, Message::SaveDraft);
    assert_eq!(app.session.comments().len(), original_count + 1);
    assert_eq!(
        app.session.comments().last().expect("new comment").body,
        "add a regression test"
    );

    let id = app.session.comments()[0].id;
    assert!(app.edit_comment(id));
    app.draft.replace_body("updated review");
    dispatch(&mut app, Message::SaveDraft);
    assert_eq!(app.session.comments()[0].body, "updated review");
    assert_eq!(app.diff_pane.focused_comment(), Some(id));
}

#[test]
fn entering_edit_mode_does_not_report_the_draft_as_pinned() {
    let mut app = app();
    let id = app.session.comments()[0].id;
    assert!(app.edit_comment(id));
    assert_eq!(app.draft.editing_comment(), Some(id));
    assert!(app.toast.message().is_none());
}

#[test]
fn jump_selects_the_anchor_file_and_scrolls_to_the_comment() {
    let mut app = app();
    let comment = app.session.comments()[0].clone();
    app.diff_pane.set_viewport_height(250.0);
    app.session.select_file(FileId(2));
    dispatch(&mut app, Message::JumpToComment(comment.id));
    assert_eq!(app.session.selected_file_id(), Some(comment.anchor.file_id));
    assert_eq!(app.diff_pane.focused_comment(), Some(comment.id));
    assert!(app.diff_pane.scroll_offsets().1 >= 0.0);
}

#[test]
fn delete_clears_edit_and_focus_state() {
    let mut app = app();
    let comment = app.session.comments()[0].clone();
    assert!(app.edit_comment(comment.id));
    app.review_panel.request_delete(comment.id);
    dispatch(&mut app, Message::DeleteComment(comment.id));
    assert_eq!(app.review_panel.pending_delete(), None);
    assert!(
        !app.session
            .comments()
            .iter()
            .any(|item| item.id == comment.id)
    );
    assert_eq!(app.draft.editing_comment(), None);
    assert_eq!(app.diff_pane.focused_comment(), None);
    assert_eq!(app.draft.anchor(), None);
}

#[test]
fn scroll_events_are_clamped_to_diff_bounds() {
    let mut app = app();
    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Scroll {
            x: 1_000_000.0,
            y: 1_000_000.0,
            viewport_height: 300.0,
            viewport_width: 500.0,
        }),
    );
    let selected_file = app.session.selected_file_id().expect("selected file id");
    let file = app.session.selected_file().expect("selected file");
    let metrics = app
        .diff_pane
        .metrics(selected_file)
        .expect("selected file metrics");
    assert_eq!(
        app.diff_pane.scroll_offsets().1,
        diff_view::max_scroll_y(file, 300.0)
    );
    assert_eq!(
        app.diff_pane.scroll_offsets().0,
        diff_view::max_scroll_x(metrics, 500.0)
    );

    dispatch(
        &mut app,
        Message::Diff(DiffEvent::Scroll {
            x: -1_000_000.0,
            y: -1_000_000.0,
            viewport_height: 300.0,
            viewport_width: 500.0,
        }),
    );
    assert_eq!(app.diff_pane.scroll_offsets(), (0.0, 0.0));
}

#[test]
fn viewed_stale_and_filter_messages_update_state() {
    let mut app = app();
    let comments_before = app.session.comments().len();
    dispatch(&mut app, Message::FileFilterChanged("markdown".into()));
    dispatch(&mut app, Message::ToggleViewedCurrent);
    dispatch(&mut app, Message::ToggleStale);
    assert_eq!(app.files.filter(), "markdown");
    assert!(
        app.session
            .selected_file_id()
            .is_some_and(|id| app.session.is_viewed(id))
    );
    assert!(app.session.is_snapshot_stale());

    dispatch(&mut app, Message::ToggleStale);
    assert!(!app.session.is_snapshot_stale());
    assert_eq!(app.session.comments().len(), comments_before);
    assert!(
        app.session
            .selected_file_id()
            .is_some_and(|id| app.diff_pane.metrics(id).is_some())
    );
}
