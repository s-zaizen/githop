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
