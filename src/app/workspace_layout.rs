pub(super) const COMPACT_WORKSPACE_WIDTH: f32 = 1080.0;
pub(super) const COMFORTABLE_WORKSPACE_WIDTH: f32 = 1440.0;
pub(super) const DEFAULT_WORKSPACE_WIDTH: f32 = 1360.0;
pub(super) const DEFAULT_WORKSPACE_HEIGHT: f32 = 840.0;
pub(super) const MIN_WORKSPACE_HEIGHT: f32 = 680.0;
pub(super) const TOP_BAR_HEIGHT: f32 = 48.0;
pub(super) const DIFF_PANEL_PADDING: f32 = 8.0;

const COMPACT_FILE_PANEL_WIDTH: f32 = 248.0;
const COMFORTABLE_FILE_PANEL_WIDTH: f32 = 288.0;
const COMPACT_REVIEW_PANEL_WIDTH: f32 = 304.0;
const COMFORTABLE_REVIEW_PANEL_WIDTH: f32 = 360.0;
const COMPACT_BRANCH_PICKER_WIDTH: f32 = 136.0;
const FULL_BRANCH_PICKER_WIDTH: f32 = 172.0;
const COMPACT_POINT_PICKER_WIDTH: f32 = 160.0;
const FULL_POINT_PICKER_WIDTH: f32 = 196.0;
const DIFF_HEADER_FULL_LABELS_MIN_WIDTH: f32 = 700.0;
const FILE_PATH_RESERVED_WIDTH: f32 = 76.0;
const FILE_PATH_COLUMN_WIDTH: f32 = 8.4;
const DIFF_PATH_RESERVED_WIDTH: f32 = 208.0;
const DIFF_PATH_COLUMN_WIDTH: f32 = 8.4;

/// Pure responsive-layout policy for the three-pane workspace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WorkspaceLayout {
    pub(super) file_panel: f32,
    pub(super) review_panel: f32,
    pub(super) diff_panel: f32,
    pub(super) branch_picker: f32,
    pub(super) point_picker: f32,
    pub(super) compact_diff_header: bool,
    pub(super) file_path_columns: usize,
    pub(super) diff_path_columns: usize,
}

impl WorkspaceLayout {
    pub(super) fn for_width(available_width: f32, review_visible: bool) -> Self {
        let progress = ((available_width - COMPACT_WORKSPACE_WIDTH)
            / (COMFORTABLE_WORKSPACE_WIDTH - COMPACT_WORKSPACE_WIDTH))
            .clamp(0.0, 1.0);
        let file_panel = lerp(
            COMPACT_FILE_PANEL_WIDTH,
            COMFORTABLE_FILE_PANEL_WIDTH,
            progress,
        );
        let review_panel = lerp(
            COMPACT_REVIEW_PANEL_WIDTH,
            COMFORTABLE_REVIEW_PANEL_WIDTH,
            progress,
        );
        let visible_review_width = if review_visible { review_panel } else { 0.0 };
        let diff_panel = (available_width - file_panel - visible_review_width).max(0.0);

        Self {
            file_panel,
            review_panel,
            diff_panel,
            branch_picker: lerp(
                COMPACT_BRANCH_PICKER_WIDTH,
                FULL_BRANCH_PICKER_WIDTH,
                progress,
            ),
            point_picker: lerp(
                COMPACT_POINT_PICKER_WIDTH,
                FULL_POINT_PICKER_WIDTH,
                progress,
            ),
            compact_diff_header: diff_panel < DIFF_HEADER_FULL_LABELS_MIN_WIDTH,
            file_path_columns: path_column_budget(
                file_panel,
                FILE_PATH_RESERVED_WIDTH,
                FILE_PATH_COLUMN_WIDTH,
            ),
            diff_path_columns: path_column_budget(
                diff_panel,
                DIFF_PATH_RESERVED_WIDTH,
                DIFF_PATH_COLUMN_WIDTH,
            ),
        }
    }
}

fn lerp(start: f32, end: f32, progress: f32) -> f32 {
    start + (end - start) * progress
}

fn path_column_budget(total_width: f32, reserved_width: f32, column_width: f32) -> usize {
    (((total_width - reserved_width).max(column_width)) / column_width).floor() as usize
}

#[cfg(test)]
mod tests;
