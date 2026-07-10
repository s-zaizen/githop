use std::collections::BTreeMap;

use crate::diff_view::{self, DiffMetrics};
use crate::model::{CommentId, DiffFile, DiffSnapshot, FileId};

/// Owns application-controlled state for the diff pane.
///
/// Immediate pointer capture remains private to `diff_view::DragState`; this object
/// owns only semantic drag state, cancellation generation, layout metrics, focus,
/// and viewport offsets.
pub(super) struct DiffPaneState {
    metrics: BTreeMap<FileId, DiffMetrics>,
    scroll_x: f32,
    scroll_y: f32,
    viewport_width: f32,
    viewport_height: f32,
    drag_active: bool,
    drag_epoch: u64,
    focused_comment: Option<CommentId>,
}

impl DiffPaneState {
    pub(super) fn new(snapshot: &DiffSnapshot) -> Self {
        let mut state = Self {
            metrics: BTreeMap::new(),
            scroll_x: 0.0,
            scroll_y: 0.0,
            viewport_width: 0.0,
            viewport_height: 0.0,
            drag_active: false,
            drag_epoch: 0,
            focused_comment: None,
        };
        state.rebuild_metrics(snapshot);
        state
    }

    pub(super) fn rebuild_metrics(&mut self, snapshot: &DiffSnapshot) {
        self.metrics = snapshot
            .files
            .iter()
            .map(|file| (file.id, DiffMetrics::new(file)))
            .collect();
        self.reset_for_file();
        self.drag_epoch = self.drag_epoch.wrapping_add(1);
    }

    pub(super) fn metrics(&self, id: FileId) -> Option<&DiffMetrics> {
        self.metrics.get(&id)
    }

    pub(super) fn begin_drag(&mut self, viewport_height: f32) {
        self.viewport_height = viewport_height;
        self.drag_active = true;
        self.focused_comment = None;
    }

    pub(super) fn end_drag(&mut self) {
        self.drag_active = false;
    }

    pub(super) fn cancel_drag(&mut self) {
        self.drag_active = false;
        self.drag_epoch = self.drag_epoch.wrapping_add(1);
    }

    pub(super) fn is_drag_active(&self) -> bool {
        self.drag_active
    }

    #[cfg(test)]
    pub(super) fn drag_epoch(&self) -> u64 {
        self.drag_epoch
    }

    pub(super) fn focused_comment(&self) -> Option<CommentId> {
        self.focused_comment
    }

    pub(super) fn focus_comment(&mut self, id: CommentId) {
        self.focused_comment = Some(id);
    }

    pub(super) fn clear_focus_if(&mut self, id: CommentId) {
        if self.focused_comment == Some(id) {
            self.focused_comment = None;
        }
    }

    pub(super) fn set_viewport_height(&mut self, height: f32) {
        self.viewport_height = height;
    }

    pub(super) fn apply_scroll(
        &mut self,
        file: &DiffFile,
        x: f32,
        y: f32,
        viewport_width: f32,
        viewport_height: f32,
    ) {
        self.viewport_width = viewport_width;
        self.viewport_height = viewport_height;
        let Some(metrics) = self.metrics(file.id) else {
            return;
        };
        let max_x = diff_view::max_scroll_x(metrics, viewport_width);
        let max_y = diff_view::max_scroll_y(file, viewport_height);
        self.scroll_x = (self.scroll_x + x).clamp(0.0, max_x);
        self.scroll_y = (self.scroll_y + y).clamp(0.0, max_y);
    }

    pub(super) fn scroll_vertical(&mut self, file: &DiffFile, step: f32, viewport_height: f32) {
        self.viewport_height = viewport_height;
        let max_y = diff_view::max_scroll_y(file, viewport_height);
        self.scroll_y = (self.scroll_y + step).clamp(0.0, max_y);
    }

    pub(super) fn reveal_row(&mut self, file: &DiffFile, row: usize) {
        let max_y = diff_view::max_scroll_y(file, self.viewport_height);
        self.scroll_y = (row as f32 * diff_view::ROW_HEIGHT - 2.0 * diff_view::ROW_HEIGHT)
            .max(0.0)
            .min(max_y);
    }

    pub(super) fn reset_for_file(&mut self) {
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        self.drag_active = false;
        self.focused_comment = None;
    }

    pub(super) fn reset_horizontal(&mut self) {
        self.scroll_x = 0.0;
    }

    pub(super) fn view_state(
        &self,
        selected: Option<(usize, usize)>,
        focused: Option<(usize, usize)>,
    ) -> diff_view::ViewState {
        diff_view::ViewState {
            selected,
            focused,
            drag_epoch: self.drag_epoch,
            scroll_y: self.scroll_y,
            scroll_x: self.scroll_x,
        }
    }

    #[cfg(test)]
    pub(super) fn scroll_offsets(&self) -> (f32, f32) {
        (self.scroll_x, self.scroll_y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn clamps_scroll_and_resets_it_when_the_selected_file_changes() {
        let (snapshot, _) = fixtures::demo();
        let file = snapshot.file(FileId(0)).expect("fixture file");
        let mut pane = DiffPaneState::new(&snapshot);

        pane.apply_scroll(file, f32::MAX, f32::MAX, 500.0, 300.0);
        let metrics = pane.metrics(file.id).expect("file metrics");
        assert_eq!(
            pane.scroll_offsets(),
            (
                diff_view::max_scroll_x(metrics, 500.0),
                diff_view::max_scroll_y(file, 300.0)
            )
        );

        pane.reset_for_file();
        assert_eq!(pane.scroll_offsets(), (0.0, 0.0));
    }

    #[test]
    fn cancellation_invalidates_only_the_application_drag_generation() {
        let (snapshot, _) = fixtures::demo();
        let mut pane = DiffPaneState::new(&snapshot);
        let initial_epoch = pane.drag_epoch();
        pane.begin_drag(300.0);
        pane.cancel_drag();

        assert!(!pane.is_drag_active());
        assert_eq!(pane.drag_epoch(), initial_epoch.wrapping_add(1));
    }
}
