use super::*;

fn app() -> GithopApp {
    GithopApp::boot_demo().0
}

fn diff(event: DiffEvent) -> Message {
    Message::Diff {
        workspace_generation: 1,
        event,
    }
}

fn target(session: &ReviewSession, file_id: FileId, row: usize) -> LineRange {
    let file = session.file(file_id).expect("fixture file exists");
    let row = &file.rows[row];
    LineRange::single(file_id, row.hunk_id, row.id)
}

fn dispatch(app: &mut GithopApp, message: Message) {
    drop(app.update(message));
}

fn press_key(
    app: &mut GithopApp,
    logical_key: keyboard::Key,
    modifiers: keyboard::Modifiers,
    repeat: bool,
) {
    dispatch(
        app,
        Message::Event(Event::Keyboard(keyboard::Event::KeyPressed {
            modified_key: logical_key.clone(),
            key: logical_key,
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat,
        })),
    )
}

#[test]
fn keyboard_shortcut_mapping_uses_only_the_platform_primary_modifier() {
    let command = keyboard::Modifiers::COMMAND;

    assert_eq!(
        keyboard_shortcut(keyboard::Key::Character("o"), command, false),
        Some(KeyboardShortcut::OpenRepository)
    );
    assert_eq!(
        keyboard_shortcut(keyboard::Key::Character("R"), command, false),
        Some(KeyboardShortcut::ReloadRepository)
    );
    assert_eq!(
        keyboard_shortcut(keyboard::Key::Character("f"), command, false),
        Some(KeyboardShortcut::FocusFileFilter)
    );
    assert_eq!(
        keyboard_shortcut(
            keyboard::Key::Named(key::Named::Escape),
            keyboard::Modifiers::NONE,
            false,
        ),
        Some(KeyboardShortcut::Escape)
    );
    assert_eq!(
        keyboard_shortcut(
            keyboard::Key::Character("o"),
            command | keyboard::Modifiers::SHIFT,
            false,
        ),
        None
    );
    assert_eq!(
        keyboard_shortcut(keyboard::Key::Character("o"), command, true),
        None
    );
}

#[test]
fn plain_typing_does_not_trigger_global_file_shortcuts() {
    assert_eq!(
        keyboard_shortcut(
            keyboard::Key::Character("/"),
            keyboard::Modifiers::NONE,
            false,
        ),
        None
    );
    assert_eq!(
        keyboard_shortcut(
            keyboard::Key::Character("v"),
            keyboard::Modifiers::NONE,
            false,
        ),
        None
    );

    let mut app = app();
    let selected = app.session.selected_file_id().expect("selected file");
    let viewed = app.session.is_viewed(selected);
    press_key(
        &mut app,
        keyboard::Key::Character("v".into()),
        keyboard::Modifiers::NONE,
        false,
    );
    assert_eq!(app.session.is_viewed(selected), viewed);
}

#[test]
fn command_open_and_reload_follow_the_existing_repository_transitions() {
    let mut empty_app = GithopApp::boot().0;
    press_key(
        &mut empty_app,
        keyboard::Key::Character("o".into()),
        keyboard::Modifiers::COMMAND,
        false,
    );
    assert!(matches!(
        empty_app.repository_load.view(),
        LoadView::Picking
    ));

    let mut loaded_app = app();
    press_key(
        &mut loaded_app,
        keyboard::Key::Character("r".into()),
        keyboard::Modifiers::COMMAND,
        false,
    );
    assert!(matches!(
        loaded_app.repository_load.view(),
        LoadView::Confirming { .. }
    ));
}

#[test]
fn escape_cancels_a_draft_before_clearing_the_file_filter() {
    let mut app = app();
    app.files.set_filter("src".into());
    app.draft.start_new(target(&app.session, FileId(0), 1));

    press_key(
        &mut app,
        keyboard::Key::Named(key::Named::Escape),
        keyboard::Modifiers::NONE,
        true,
    );
    assert!(app.draft.is_active());
    assert_eq!(app.files.filter(), "src");

    press_key(
        &mut app,
        keyboard::Key::Named(key::Named::Escape),
        keyboard::Modifiers::NONE,
        false,
    );
    assert!(!app.draft.is_active());
    assert_eq!(app.files.filter(), "src");

    press_key(
        &mut app,
        keyboard::Key::Named(key::Named::Escape),
        keyboard::Modifiers::NONE,
        false,
    );
    assert_eq!(app.files.filter(), "");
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
        diff(DiffEvent::Begin {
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
        diff(DiffEvent::Begin {
            file_id: first_start.file_id,
            hunk_id: first_start.hunk_id,
            line_id: first_start.start,
            viewport_height: 500.0,
        }),
    );
    dispatch(
        &mut app,
        diff(DiffEvent::Drag {
            target: Some((first_end.file_id, first_end.hunk_id, first_end.end)),
            hit_hunk_boundary: false,
            scroll_step: 0.0,
            viewport_height: 500.0,
        }),
    );
    dispatch(&mut app, diff(DiffEvent::End));

    let mixed_start = target(&app.session, FileId(0), 3);
    let mixed_end = target(&app.session, FileId(0), 5);
    dispatch(
        &mut app,
        diff(DiffEvent::Begin {
            file_id: mixed_start.file_id,
            hunk_id: mixed_start.hunk_id,
            line_id: mixed_start.start,
            viewport_height: 500.0,
        }),
    );
    dispatch(
        &mut app,
        diff(DiffEvent::Drag {
            target: Some((mixed_end.file_id, mixed_end.hunk_id, mixed_end.end)),
            hit_hunk_boundary: false,
            scroll_step: 0.0,
            viewport_height: 500.0,
        }),
    );
    dispatch(&mut app, diff(DiffEvent::End));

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
        diff(DiffEvent::Begin {
            file_id: start.file_id,
            hunk_id: start.hunk_id,
            line_id: start.start,
            viewport_height: 500.0,
        }),
    );
    dispatch(
        &mut app,
        diff(DiffEvent::Drag {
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
        diff(DiffEvent::Begin {
            file_id: start.file_id,
            hunk_id: start.hunk_id,
            line_id: start.start,
            viewport_height: 100.0,
        }),
    );
    dispatch(&mut app, diff(DiffEvent::Cancel));
    let scroll_before = app.diff_pane.scroll_offsets().1;
    dispatch(
        &mut app,
        diff(DiffEvent::Drag {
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
        diff(DiffEvent::Scroll {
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
        diff(DiffEvent::Scroll {
            x: -1_000_000.0,
            y: -1_000_000.0,
            viewport_height: 300.0,
            viewport_width: 500.0,
        }),
    );
    assert_eq!(app.diff_pane.scroll_offsets(), (0.0, 0.0));
}

#[test]
fn file_panel_controls_update_presentation_without_changing_selection() {
    let mut app = app();
    let selected = app.session.selected_file_id();
    dispatch(&mut app, Message::FileFilterChanged("markdown".into()));
    dispatch(&mut app, Message::FileHideViewedChanged(true));
    dispatch(
        &mut app,
        Message::SetViewed(selected.expect("selected file"), true),
    );
    assert_eq!(app.files.filter(), "markdown");
    assert!(app.files.hide_viewed());
    assert_eq!(app.session.selected_file_id(), selected);
    assert!(
        app.session
            .selected_file_id()
            .is_some_and(|id| app.session.is_viewed(id))
    );
}

#[test]
fn production_boot_starts_without_a_repository() {
    let app = GithopApp::boot().0;

    assert!(app.repository_root.is_none());
    assert!(app.session.snapshot().files.is_empty());
    assert_eq!(app.repository_load.view(), LoadView::Idle);
}

#[test]
fn opening_is_blocked_by_a_dirty_draft() {
    let mut app = app();
    let anchor = target(&app.session, FileId(0), 1);
    app.draft.start_new(anchor);
    app.draft.replace_body("unsaved review");

    dispatch(&mut app, Message::OpenRepository);

    assert_eq!(app.repository_load.view(), LoadView::Idle);
    assert_eq!(
        app.toast.message(),
        Some("Save or cancel the draft before starting another review")
    );
}

#[test]
fn comparison_selection_uses_the_existing_review_replacement_guard() {
    let mut app = app();
    let comparison = ComparisonSelection::new(
        ComparisonBranch::LocalBranch(RepoPath::from("refs/heads/topic")),
        ComparisonPoint::Commit("0".repeat(40)),
        ComparisonPoint::BranchTip,
    );
    drop(app.select_comparison(comparison.clone()));

    assert!(matches!(
        app.repository_load.view(),
        LoadView::Confirming { .. }
    ));
    let (_, request) = app.repository_load.confirm().expect("comparison request");
    assert_eq!(request.comparison(), &comparison);
}

#[test]
fn selecting_the_current_branch_again_is_a_noop() {
    let mut app = app();
    let branch = app
        .comparison
        .selected_branch()
        .expect("default branch option")
        .clone();

    dispatch(&mut app, Message::SelectComparisonBranch(branch));

    assert_eq!(app.repository_load.view(), LoadView::Idle);
}

#[test]
fn selecting_another_branch_resets_both_points_in_one_guarded_request() {
    let mut app = app();
    let comparison = ComparisonSelection::for_branch(ComparisonBranch::LocalBranch(
        RepoPath::from("refs/heads/topic"),
    ));

    drop(app.select_comparison(comparison.clone()));

    let (_, request) = app.repository_load.confirm().expect("branch request");
    assert_eq!(request.comparison(), &comparison);
}

#[test]
fn changing_either_point_preserves_the_branch_and_opposite_point() {
    let mut a_app = app();
    let a_selection = a_app
        .comparison
        .selection()
        .with_a(ComparisonPoint::Commit("1".repeat(40)));
    drop(a_app.select_comparison(a_selection.clone()));
    let (_, a_request) = a_app
        .repository_load
        .confirm()
        .expect("A comparison request");
    assert_eq!(a_request.comparison(), &a_selection);
    assert_eq!(a_selection.branch(), &ComparisonBranch::CheckedOut);
    assert_eq!(a_selection.b(), Some(&ComparisonPoint::BranchTip));

    let mut b_app = app();
    let b_selection = b_app
        .comparison
        .selection()
        .with_b(ComparisonPoint::Commit("0".repeat(40)));
    drop(b_app.select_comparison(b_selection.clone()));
    let (_, b_request) = b_app
        .repository_load
        .confirm()
        .expect("B comparison request");
    assert_eq!(b_request.comparison(), &b_selection);
    assert_eq!(b_selection.branch(), &ComparisonBranch::CheckedOut);
    assert_eq!(b_selection.a(), Some(&ComparisonPoint::BranchTip));
}

#[test]
fn a_dirty_draft_blocks_comparison_selection() {
    let mut app = app();
    app.draft.start_new(target(&app.session, FileId(0), 1));
    app.draft.replace_body("unsaved feedback");

    drop(app.select_comparison(ComparisonSelection::new(
        ComparisonBranch::LocalBranch(RepoPath::from("refs/heads/topic")),
        ComparisonPoint::Commit("0".repeat(40)),
        ComparisonPoint::BranchTip,
    )));

    assert_eq!(app.repository_load.view(), LoadView::Idle);
    assert_eq!(
        app.toast.message(),
        Some("Save or cancel the draft before starting another review")
    );
}

#[test]
fn returning_to_a_loaded_window_marks_the_fixed_snapshot_for_refresh() {
    let mut app = app();
    assert!(!app.session.is_snapshot_stale());

    dispatch(
        &mut app,
        Message::Event(Event::Window(window::Event::Focused)),
    );

    assert!(app.session.is_snapshot_stale());
}

#[test]
fn focus_regain_is_not_lost_while_a_repository_overlay_is_open() {
    let mut app = app();
    app.repository_load.begin_pick();

    dispatch(
        &mut app,
        Message::Event(Event::Window(window::Event::Focused)),
    );

    assert!(app.session.is_snapshot_stale());
    assert!(matches!(app.repository_load.view(), LoadView::Picking));
}

#[test]
fn cancelling_the_folder_picker_preserves_the_empty_workspace() {
    let mut app = GithopApp::boot().0;
    dispatch(&mut app, Message::OpenRepository);
    let generation = app
        .repository_load
        .current_generation()
        .expect("picker generation");

    dispatch(
        &mut app,
        Message::FolderPicked {
            generation,
            path: None,
        },
    );

    assert_eq!(app.repository_load.view(), LoadView::Idle);
    assert!(app.repository_root.is_none());
}

#[test]
fn saved_review_requires_confirmation_before_open_or_reload() {
    let mut app = app();
    let original_snapshot = app.session.snapshot().snapshot_id.clone();
    dispatch(&mut app, Message::OpenRepository);
    let generation = app
        .repository_load
        .current_generation()
        .expect("picker generation");
    let replacement = PathBuf::from("replacement");

    dispatch(
        &mut app,
        Message::FolderPicked {
            generation,
            path: Some(replacement.clone()),
        },
    );
    assert!(matches!(
        app.repository_load.view(),
        LoadView::Confirming { path, .. } if path == replacement
    ));
    dispatch(&mut app, Message::CancelRepositoryLoad);
    assert_eq!(app.session.snapshot().snapshot_id, original_snapshot);

    dispatch(&mut app, Message::ReloadRepository);
    assert!(matches!(
        app.repository_load.view(),
        LoadView::Confirming { .. }
    ));
    dispatch(&mut app, Message::ConfirmRepositoryLoad);
    assert!(matches!(
        app.repository_load.view(),
        LoadView::Loading { .. }
    ));
}

#[test]
fn loading_freezes_review_mutations() {
    let mut app = GithopApp::boot().0;
    let selection = app.repository_load.begin_reload(
        PathBuf::from("repo"),
        ComparisonSelection::default(),
        false,
    );
    assert!(matches!(selection, FolderSelection::Load { .. }));

    dispatch(
        &mut app,
        Message::FileFilterChanged("must not apply".into()),
    );
    dispatch(&mut app, Message::FileHideViewedChanged(true));

    assert_eq!(app.files.filter(), "");
    assert!(!app.files.hide_viewed());
}

#[test]
fn stale_load_result_cannot_replace_the_current_workspace() {
    let mut app = GithopApp::boot().0;
    let FolderSelection::Load {
        generation: stale, ..
    } = app.repository_load.begin_reload(
        PathBuf::from("stale"),
        ComparisonSelection::default(),
        false,
    )
    else {
        panic!("load should start");
    };
    let current = app.repository_load.begin_pick();
    let (snapshot, _) = fixtures::demo();

    dispatch(
        &mut app,
        Message::RepositoryLoaded {
            generation: stale,
            result: Box::new(Ok(LoadedRepository {
                root: PathBuf::from("stale"),
                snapshot,
                comparison: ComparisonCatalog::default(),
            })),
        },
    );

    assert!(app.repository_root.is_none());
    assert_eq!(app.repository_load.current_generation(), Some(current));
}

#[test]
fn load_error_is_persistent_and_preserves_the_current_review() {
    let mut app = app();
    let original_snapshot = app.session.snapshot().snapshot_id.clone();
    let FolderSelection::Load { generation, .. } = app.repository_load.begin_reload(
        PathBuf::from("broken"),
        ComparisonSelection::default(),
        false,
    ) else {
        panic!("load should start");
    };

    dispatch(
        &mut app,
        Message::RepositoryLoaded {
            generation,
            result: Box::new(Err(RepositoryLoadError::Git {
                stage: crate::backend::GitStage::Index,
                message: "cannot read index".into(),
            })),
        },
    );

    assert_eq!(app.session.snapshot().snapshot_id, original_snapshot);
    assert!(matches!(
        app.repository_load.view(),
        LoadView::Failed {
            message: "index: cannot read index",
            ..
        }
    ));

    dispatch(&mut app, Message::FileFilterChanged("blocked".into()));
    assert_eq!(app.files.filter(), "");
}

#[test]
fn successful_load_atomically_resets_review_and_canvas_generation() {
    let mut app = app();
    let old_workspace_generation = app.workspace_generation;
    let old_drag_epoch = app.diff_pane.drag_epoch();
    let anchor = target(&app.session, FileId(0), 1);
    app.draft.start_new(anchor);
    app.files.set_filter("old filter".into());
    app.files.set_hide_viewed(true);
    app.review_panel
        .request_delete(app.session.comments()[0].id);
    let FolderSelection::Load { generation, .. } = app.repository_load.begin_reload(
        PathBuf::from("selected"),
        ComparisonSelection::default(),
        false,
    ) else {
        panic!("load should start");
    };
    let (snapshot, _) = fixtures::demo();
    let snapshot_id = snapshot.snapshot_id.clone();
    let loaded_root = PathBuf::from("canonical");

    dispatch(
        &mut app,
        Message::RepositoryLoaded {
            generation,
            result: Box::new(Ok(LoadedRepository {
                root: loaded_root.clone(),
                snapshot,
                comparison: ComparisonCatalog::default(),
            })),
        },
    );

    assert_eq!(app.repository_root, Some(loaded_root));
    assert_eq!(app.session.snapshot().snapshot_id, snapshot_id);
    assert!(app.session.comments().is_empty());
    assert!(app.session.review().viewed.is_empty());
    assert!(!app.draft.is_active());
    assert_eq!(app.files.filter(), "");
    assert!(app.files.hide_viewed());
    assert_eq!(app.review_panel.pending_delete(), None);
    assert_ne!(app.workspace_generation, old_workspace_generation);
    assert_ne!(app.diff_pane.drag_epoch(), old_drag_epoch);
    assert_eq!(app.repository_load.view(), LoadView::Idle);
}

#[test]
fn successful_clean_repository_has_no_selected_file() {
    let mut app = GithopApp::boot().0;
    let FolderSelection::Load { generation, .. } = app.repository_load.begin_reload(
        PathBuf::from("clean"),
        ComparisonSelection::default(),
        false,
    ) else {
        panic!("load should start");
    };
    let snapshot = DiffSnapshot {
        repository: "clean".into(),
        from_label: "HEAD".into(),
        to_label: "Working Tree".into(),
        snapshot_id: "diff:clean".into(),
        files: Vec::new(),
    };

    dispatch(
        &mut app,
        Message::RepositoryLoaded {
            generation,
            result: Box::new(Ok(LoadedRepository {
                root: PathBuf::from("canonical-clean"),
                snapshot,
                comparison: ComparisonCatalog::default(),
            })),
        },
    );

    assert!(app.repository_root.is_some());
    assert!(app.session.snapshot().files.is_empty());
    assert_eq!(app.session.selected_file_id(), None);
}

#[test]
fn preview_only_repository_can_be_marked_viewed() {
    let mut app = GithopApp::boot().0;
    let FolderSelection::Load { generation, .. } = app.repository_load.begin_reload(
        PathBuf::from("binary"),
        ComparisonSelection::default(),
        false,
    ) else {
        panic!("load should start");
    };
    let file_id = FileId(0);
    let snapshot = DiffSnapshot {
        repository: "binary".into(),
        from_label: "HEAD".into(),
        to_label: "Working Tree".into(),
        snapshot_id: "diff:binary".into(),
        files: vec![crate::model::DiffFile {
            id: file_id,
            old_path: None,
            new_path: Some("asset.bin".into()),
            status: crate::model::FileStatus::Added,
            content: crate::model::DiffContent::Binary {
                old_bytes: None,
                new_bytes: Some(3),
                old_digest: None,
                new_digest: Some("digest".into()),
            },
            old_mode: None,
            new_mode: Some(0o100644),
            language: "text",
            additions: 0,
            deletions: 0,
            rows: Vec::new(),
        }],
    };

    dispatch(
        &mut app,
        Message::RepositoryLoaded {
            generation,
            result: Box::new(Ok(LoadedRepository {
                root: PathBuf::from("canonical-binary"),
                snapshot,
                comparison: ComparisonCatalog::default(),
            })),
        },
    );
    dispatch(&mut app, Message::SetViewed(file_id, true));

    assert!(app.session.is_viewed(file_id));
}

#[test]
fn an_empty_text_change_has_no_commentable_rows() {
    let mut app = GithopApp::boot().0;
    let FolderSelection::Load { generation, .. } = app.repository_load.begin_reload(
        PathBuf::from("empty"),
        ComparisonSelection::default(),
        false,
    ) else {
        panic!("load should start");
    };
    let (mut snapshot, _) = fixtures::demo();
    snapshot.repository = "empty".into();
    snapshot.snapshot_id = "diff:empty".into();
    snapshot.files.truncate(1);
    let file = &mut snapshot.files[0];
    file.old_path = None;
    file.status = crate::model::FileStatus::Added;
    file.old_mode = None;
    file.additions = 0;
    file.deletions = 0;
    file.rows.clear();

    dispatch(
        &mut app,
        Message::RepositoryLoaded {
            generation,
            result: Box::new(Ok(LoadedRepository {
                root: PathBuf::from("canonical-empty"),
                snapshot,
                comparison: ComparisonCatalog::default(),
            })),
        },
    );

    assert!(
        app.session
            .selected_file()
            .is_some_and(|file| !file.has_selectable_rows())
    );
}

#[test]
fn late_canvas_event_from_the_previous_workspace_is_ignored() {
    let mut app = app();
    let old_generation = app.workspace_generation;
    let FolderSelection::Load { generation, .. } = app.repository_load.begin_reload(
        PathBuf::from("selected"),
        ComparisonSelection::default(),
        false,
    ) else {
        panic!("load should start");
    };
    let (snapshot, _) = fixtures::demo();
    let range = target(
        &ReviewSession::new(snapshot.clone(), ReviewState::default()).expect("fixture snapshot"),
        FileId(0),
        1,
    );
    dispatch(
        &mut app,
        Message::RepositoryLoaded {
            generation,
            result: Box::new(Ok(LoadedRepository {
                root: PathBuf::from("canonical"),
                snapshot,
                comparison: ComparisonCatalog::default(),
            })),
        },
    );

    dispatch(
        &mut app,
        Message::Diff {
            workspace_generation: old_generation,
            event: DiffEvent::Begin {
                file_id: range.file_id,
                hunk_id: range.hunk_id,
                line_id: range.start,
                viewport_height: 500.0,
            },
        },
    );

    assert!(!app.draft.is_active());
    assert!(!app.diff_pane.is_drag_active());
}
