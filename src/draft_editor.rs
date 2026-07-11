use iced::widget::text_editor;

use crate::model::{CommentId, LineRange, ReviewComment, ReviewDraft};

/// Owns the lifecycle and editor state of the one active review draft.
///
/// The enum prevents partially-valid combinations such as an editing comment
/// without an anchor or editor content.
pub struct DraftEditor {
    state: DraftState,
}

/// Borrowed, internally consistent data needed to render the active draft.
pub(crate) struct ActiveDraftView<'a> {
    pub(crate) anchor: LineRange,
    pub(crate) editing_comment: Option<CommentId>,
    pub(crate) content: &'a text_editor::Content,
    pub(crate) is_dirty: bool,
    pub(crate) can_save: bool,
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
    pub(crate) fn active_view(&self) -> Option<ActiveDraftView<'_>> {
        let (anchor, editing_comment, content) = match &self.state {
            DraftState::Idle => return None,
            DraftState::New { anchor, content } => (*anchor, None, content),
            DraftState::Editing {
                comment_id,
                anchor,
                content,
            } => (*anchor, Some(*comment_id), content),
        };
        let can_save = !content.text().trim().is_empty();
        Some(ActiveDraftView {
            anchor,
            editing_comment,
            content,
            is_dirty: editing_comment.is_some() || can_save,
            can_save,
        })
    }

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

    #[cfg(test)]
    pub fn body(&self) -> Option<String> {
        self.active_view().map(|draft| draft.content.text())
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
mod tests;
