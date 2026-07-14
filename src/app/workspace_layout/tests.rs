use super::*;

#[test]
fn clamps_and_interpolates_between_supported_sizes() {
    let below = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH - 200.0, true);
    assert_eq!(below.file_panel, COMPACT_FILE_PANEL_WIDTH);
    assert_eq!(below.review_panel, COMPACT_REVIEW_PANEL_WIDTH);

    let above = WorkspaceLayout::for_width(COMFORTABLE_WORKSPACE_WIDTH + 200.0, true);
    assert_eq!(above.file_panel, COMFORTABLE_FILE_PANEL_WIDTH);
    assert_eq!(above.review_panel, COMFORTABLE_REVIEW_PANEL_WIDTH);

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
}

#[test]
fn diff_header_density_follows_the_space_available() {
    let minimum = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH, true);
    assert!(minimum.compact_diff_header);

    let default = WorkspaceLayout::for_width(DEFAULT_WORKSPACE_WIDTH, true);
    assert!(!default.compact_diff_header);

    let comfortable = WorkspaceLayout::for_width(COMFORTABLE_WORKSPACE_WIDTH, true);
    assert!(!comfortable.compact_diff_header);

    let without_review = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH, false);
    assert!(!without_review.compact_diff_header);
}

#[test]
fn minimum_workspace_keeps_a_wide_diff_canvas() {
    let layout = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH, true);
    let diff_canvas = layout.diff_panel - 2.0 * DIFF_PANEL_PADDING;

    assert_eq!(layout.file_panel, 248.0);
    assert_eq!(layout.review_panel, 304.0);
    assert_eq!(layout.diff_panel, 528.0);
    assert_eq!(diff_canvas, 512.0);
    assert_eq!(layout.file_path_columns, 20);
    assert_eq!(layout.diff_path_columns, 38);
}

#[test]
fn comfortable_workspace_prioritizes_the_diff_canvas() {
    let layout = WorkspaceLayout::for_width(COMFORTABLE_WORKSPACE_WIDTH, true);

    assert_eq!(layout.file_panel, 288.0);
    assert_eq!(layout.review_panel, 360.0);
    assert_eq!(layout.diff_panel, 792.0);
    assert_eq!(layout.file_path_columns, 25);
    assert_eq!(layout.diff_path_columns, 69);
}

#[test]
fn default_window_keeps_full_panel_labels_without_starving_the_diff() {
    let layout = WorkspaceLayout::for_width(DEFAULT_WORKSPACE_WIDTH, true);
    assert!(layout.diff_panel >= 730.0);
    assert!(!layout.compact_diff_header);
}

#[test]
fn top_control_sizes_follow_the_tested_density_breakpoint() {
    let minimum = WorkspaceLayout::for_width(1080.0, false);
    assert_eq!(minimum.branch_picker, 136.0);
    assert_eq!(minimum.point_picker, 160.0);

    let default = WorkspaceLayout::for_width(1360.0, false);
    assert_eq!(default.branch_picker, 164.0);
    assert_eq!(default.point_picker, 188.0);

    let full = WorkspaceLayout::for_width(1440.0, false);
    assert_eq!(full.branch_picker, 172.0);
    assert_eq!(full.point_picker, 196.0);
}

#[test]
fn omitting_review_reassigns_its_width_to_the_diff() {
    let with_review = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH, true);
    let without_review = WorkspaceLayout::for_width(COMPACT_WORKSPACE_WIDTH, false);

    assert_eq!(
        without_review.diff_panel,
        with_review.diff_panel + with_review.review_panel
    );
    assert!(without_review.diff_path_columns > with_review.diff_path_columns);
}
