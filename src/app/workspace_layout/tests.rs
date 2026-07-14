use super::*;

#[test]
fn clamps_and_interpolates_between_supported_sizes() {
    let below = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH - 200.0, true);
    assert_eq!(below.file_panel, COMPACT_FILE_PANEL_WIDTH);
    assert_eq!(below.review_panel, COMPACT_REVIEW_PANEL_WIDTH);
    assert!(below.compact_labels);

    let above = WorkspaceLayout::for_width(COMFORTABLE_WORKSPACE_WIDTH + 200.0, true);
    assert_eq!(above.file_panel, COMFORTABLE_FILE_PANEL_WIDTH);
    assert_eq!(above.review_panel, COMFORTABLE_REVIEW_PANEL_WIDTH);
    assert!(!above.compact_labels);

    let midpoint = WorkspaceLayout::for_width(
        COMPACT_WORKSPACE_WIDTH + (COMFORTABLE_WORKSPACE_WIDTH - COMPACT_WORKSPACE_WIDTH) / 2.0,
        true,
    );
    assert_eq!(
        midpoint.file_panel,
        (COMPACT_FILE_PANEL_WIDTH + COMFORTABLE_FILE_PANEL_WIDTH) / 2.0
    );
    assert_eq!(
        midpoint.review_panel,
        (COMPACT_REVIEW_PANEL_WIDTH + COMFORTABLE_REVIEW_PANEL_WIDTH) / 2.0
    );
    assert!(midpoint.compact_labels);

    assert!(WorkspaceLayout::for_width(COMPACT_LABELS_UNTIL, true).compact_labels);
    assert!(!WorkspaceLayout::for_width(COMPACT_LABELS_UNTIL + 1.0, true).compact_labels);
}

#[test]
fn minimum_workspace_keeps_a_wide_diff_canvas() {
    let layout = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH, true);
    let diff_canvas = layout.diff_panel - 2.0 * DIFF_PANEL_PADDING;

    assert_eq!(layout.file_panel, 220.0);
    assert_eq!(layout.review_panel, 304.0);
    assert_eq!(layout.diff_panel, 556.0);
    assert_eq!(diff_canvas, 544.0);
    assert_eq!(layout.file_path_columns, 20);
    assert_eq!(layout.diff_path_columns, 41);
}

#[test]
fn comfortable_workspace_prioritizes_the_diff_canvas() {
    let layout = WorkspaceLayout::for_width(COMFORTABLE_WORKSPACE_WIDTH, true);

    assert_eq!(layout.file_panel, 256.0);
    assert_eq!(layout.review_panel, 360.0);
    assert_eq!(layout.diff_panel, 824.0);
    assert_eq!(layout.file_path_columns, 25);
    assert_eq!(layout.diff_path_columns, 73);
}

#[test]
fn default_window_is_compact_without_starving_the_diff() {
    let layout = WorkspaceLayout::for_width(DEFAULT_WORKSPACE_WIDTH, true);
    assert!(layout.diff_panel >= 760.0);
    assert!(layout.compact_labels);
}

#[test]
fn closing_review_reassigns_its_width_to_the_diff() {
    let open = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH, true);
    let closed = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH, false);

    assert_eq!(closed.diff_panel, open.diff_panel + open.review_panel);
    assert!(closed.diff_path_columns > open.diff_path_columns);
}

#[test]
fn comparison_control_widths_follow_workspace_density() {
    let compact = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH, true);
    assert_eq!(compact.branch_picker, COMPACT_BRANCH_PICKER_WIDTH);
    assert_eq!(compact.point_picker, COMPACT_POINT_PICKER_WIDTH);

    let comfortable = WorkspaceLayout::for_width(COMFORTABLE_WORKSPACE_WIDTH, true);
    assert_eq!(comfortable.branch_picker, COMFORTABLE_BRANCH_PICKER_WIDTH);
    assert_eq!(comfortable.point_picker, COMFORTABLE_POINT_PICKER_WIDTH);
}
