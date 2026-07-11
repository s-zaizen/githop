use super::*;
use crate::model::{FileId, HunkId, LineId};

fn anchor(line: usize) -> LineRange {
    LineRange::single(FileId(0), HunkId(0), LineId(line))
}

fn type_text(draft: &mut DraftEditor, value: &str) {
    draft.perform(text_editor::Action::Edit(text_editor::Edit::Paste(
        std::sync::Arc::new(value.to_owned()),
    )));
}

#[test]
fn a_new_empty_selection_is_active_but_not_dirty() {
    let mut draft = DraftEditor::default();
    assert!(!draft.start_new(anchor(1)).was_dirty());
    assert!(draft.is_active());
    assert!(!draft.is_dirty());
    assert!(!draft.active_view().is_some_and(|view| view.can_save));
    let view = draft.active_view().expect("new draft view");
    assert_eq!(view.anchor, anchor(1));
    assert_eq!(view.editing_comment, None);
    assert!(!view.is_dirty);
    assert!(!view.can_save);

    type_text(&mut draft, "new feedback");
    assert!(draft.is_dirty());
    assert!(draft.active_view().is_some_and(|view| view.can_save));
    assert!(matches!(
        draft.submission(),
        Some(ReviewDraft::New { anchor: value, body })
            if value == anchor(1) && body == "new feedback"
    ));
}

#[test]
fn editing_is_dirty_even_when_the_body_is_blank() {
    let comment = ReviewComment {
        id: CommentId(7),
        anchor: anchor(2),
        body: String::new(),
    };
    let mut draft = DraftEditor::default();
    assert!(draft.start_editing(&comment));
    assert!(draft.is_dirty());
    assert_eq!(draft.editing_comment(), Some(comment.id));
    assert!(!draft.active_view().is_some_and(|view| view.can_save));
}

#[test]
fn a_new_selection_atomically_replaces_the_previous_draft() {
    let mut draft = DraftEditor::default();
    draft.start_new(anchor(1));
    type_text(&mut draft, "discard me");

    assert!(draft.start_new(anchor(3)).was_dirty());
    assert_eq!(draft.anchor(), Some(anchor(3)));
    assert_eq!(draft.body().as_deref(), Some(""));
    assert_eq!(draft.editing_comment(), None);
}

#[test]
fn a_dirty_draft_blocks_entering_edit_mode() {
    let mut draft = DraftEditor::default();
    draft.start_new(anchor(1));
    type_text(&mut draft, "unsaved");
    let comment = ReviewComment {
        id: CommentId(1),
        anchor: anchor(2),
        body: "saved".into(),
    };

    assert!(!draft.start_editing(&comment));
    assert_eq!(draft.anchor(), Some(anchor(1)));
    assert_eq!(draft.editing_comment(), None);
}
