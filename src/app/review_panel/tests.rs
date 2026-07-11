use super::*;

#[test]
fn tab_visibility_and_delete_confirmation_have_explicit_transitions() {
    let mut panel = ReviewPanelState::default();
    assert!(panel.is_open());
    assert_eq!(panel.tab, ReviewTab::Comments);

    panel.open_export();
    assert_eq!(panel.tab, ReviewTab::Export);
    assert!(!panel.try_close(true));
    assert!(panel.is_open());

    assert!(panel.try_close(false));
    assert!(!panel.is_open());
    panel.open_comments();
    assert!(panel.is_open());
    assert_eq!(panel.tab, ReviewTab::Comments);

    let id = CommentId(7);
    panel.request_delete(id);
    assert_eq!(panel.pending_delete(), Some(id));
    panel.clear_delete();
    assert_eq!(panel.pending_delete(), None);
}
