use iced::widget::text_editor;

use crate::model::{CommentId, LineRange, ReviewComment, ReviewDraft};

/// Owns the lifecycle and editor state of the one active review draft.
///
/// The enum prevents partially-valid combinations such as an editing comment
/// without an anchor or editor content.
pub struct DraftEditor {
    state: DraftState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftDiscard {
    was_dirty: bool,
}

impl DraftDiscard {
    pub fn was_dirty(self) -> bool {
        self.was_dirty
    }
}

enum DraftState {
    Idle,
    New {
        anchor: LineRange,
        content: text_editor::Content,
    },
    Editing {
        comment_id: CommentId,
        anchor: LineRange,
        content: text_editor::Content,
    },
}

impl Default for DraftEditor {
    fn default() -> Self {
        Self {
            state: DraftState::Idle,
        }
    }
}

impl DraftEditor {
    pub fn anchor(&self) -> Option<LineRange> {
        match &self.state {
            DraftState::Idle => None,
            DraftState::New { anchor, .. } | DraftState::Editing { anchor, .. } => Some(*anchor),
        }
    }

    pub fn editing_comment(&self) -> Option<CommentId> {
        match &self.state {
            DraftState::Editing { comment_id, .. } => Some(*comment_id),
            DraftState::Idle | DraftState::New { .. } => None,
        }
    }

    pub fn content(&self) -> Option<&text_editor::Content> {
        match &self.state {
            DraftState::Idle => None,
            DraftState::New { content, .. } | DraftState::Editing { content, .. } => Some(content),
        }
    }

    #[cfg(test)]
    pub fn body(&self) -> Option<String> {
        self.content().map(text_editor::Content::text)
    }

    pub fn is_active(&self) -> bool {
        !matches!(&self.state, DraftState::Idle)
    }

    pub fn is_dirty(&self) -> bool {
        match &self.state {
            DraftState::Idle => false,
            DraftState::New { content, .. } => !content.text().trim().is_empty(),
            DraftState::Editing { .. } => true,
        }
    }

    pub fn can_save(&self) -> bool {
        self.content()
            .is_some_and(|content| !content.text().trim().is_empty())
    }

    pub fn submission(&self) -> Option<ReviewDraft> {
        match &self.state {
            DraftState::Idle => None,
            DraftState::New { anchor, content } => {
                let body = content.text();
                (!body.trim().is_empty()).then_some(ReviewDraft::New {
                    anchor: *anchor,
                    body,
                })
            }
            DraftState::Editing {
                comment_id,
                anchor,
                content,
            } => {
                let body = content.text();
                (!body.trim().is_empty()).then_some(ReviewDraft::Edit {
                    comment_id: *comment_id,
                    anchor: *anchor,
                    body,
                })
            }
        }
    }

    pub fn perform(&mut self, action: text_editor::Action) {
        match &mut self.state {
            DraftState::Idle => {}
            DraftState::New { content, .. } | DraftState::Editing { content, .. } => {
                content.perform(action);
            }
        }
    }

    /// Replaces any current draft with a new selection and reports whether dirty
    /// content or an edit was discarded.
    pub fn start_new(&mut self, anchor: LineRange) -> DraftDiscard {
        let outcome = DraftDiscard {
            was_dirty: self.is_dirty(),
        };
        self.state = DraftState::New {
            anchor,
            content: text_editor::Content::new(),
        };
        outcome
    }

    pub fn start_editing(&mut self, comment: &ReviewComment) -> bool {
        if self.is_dirty() {
            return false;
        }
        self.state = DraftState::Editing {
            comment_id: comment.id,
            anchor: comment.anchor,
            content: text_editor::Content::with_text(&comment.body),
        };
        true
    }

    pub fn update_anchor(&mut self, anchor: LineRange) -> bool {
        match &mut self.state {
            DraftState::Idle => false,
            DraftState::New {
                anchor: current, ..
            }
            | DraftState::Editing {
                anchor: current, ..
            } => {
                *current = anchor;
                true
            }
        }
    }

    /// Clears the draft and reports whether dirty content or an edit was discarded.
    pub fn discard(&mut self) -> DraftDiscard {
        let outcome = DraftDiscard {
            was_dirty: self.is_dirty(),
        };
        self.state = DraftState::Idle;
        outcome
    }

    /// Clears a successfully saved draft without classifying it as discarded.
    pub fn finish(&mut self) {
        self.state = DraftState::Idle;
    }

    pub fn clear_if_editing(&mut self, id: CommentId) -> bool {
        if self.editing_comment() == Some(id) {
            self.state = DraftState::Idle;
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    pub(crate) fn replace_body(&mut self, body: &str) {
        match &mut self.state {
            DraftState::Idle => {}
            DraftState::New { content, .. } | DraftState::Editing { content, .. } => {
                *content = text_editor::Content::with_text(body);
            }
        }
    }
}

#[cfg(test)]
mod tests {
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
        assert!(!draft.can_save());

        type_text(&mut draft, "new feedback");
        assert!(draft.is_dirty());
        assert!(draft.can_save());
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
        assert!(!draft.can_save());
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
}
