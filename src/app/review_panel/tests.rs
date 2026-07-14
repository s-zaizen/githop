use super::*;

#[test]
fn tab_and_delete_confirmation_have_explicit_transitions() {
    let mut panel = ReviewPanelState::default();
    assert_eq!(panel.tab, ReviewTab::Comments);

    panel.open_export();
    assert_eq!(panel.tab, ReviewTab::Export);
    panel.open_comments();
    assert_eq!(panel.tab, ReviewTab::Comments);

    let id = CommentId(7);
    panel.request_delete(id);
    assert_eq!(panel.pending_delete(), Some(id));
    panel.clear_delete();
    assert_eq!(panel.pending_delete(), None);
}

#[test]
fn count_labels_use_singular_and_plural_forms() {
    assert_eq!(count_label(0, "file", "files"), "0 files");
    assert_eq!(count_label(1, "file", "files"), "1 file");
    assert_eq!(count_label(2, "file", "files"), "2 files");
}
