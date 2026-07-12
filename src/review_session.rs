use std::collections::BTreeSet;

use crate::model::{
    CommentId, DiffFile, DiffSnapshot, FileId, HunkId, LineId, LineKind, LineRange, ReviewComment,
    ReviewDraft, ReviewState,
};

/// Owns the backend-independent state and use cases of one immutable review snapshot.
///
/// Presentation state such as scroll offsets, pointer capture, and editor cursor state
/// deliberately lives outside this object.
pub struct ReviewSession {
    snapshot: DiffSnapshot,
    review: ReviewState,
    selected_file: Option<FileId>,
    snapshot_stale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextUnviewed {
    Selected(FileId),
    AllViewed,
    CurrentRemainsUnviewed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedDraft {
    Created(CommentId),
    Updated(CommentId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveDraftError {
    EmptyBody,
    InvalidAnchor,
    MissingComment,
    CommentIdExhausted,
}

impl std::fmt::Display for SaveDraftError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::EmptyBody => "A review comment cannot be empty",
            Self::InvalidAnchor => "The selected diff lines are no longer available",
            Self::MissingComment => "The comment being edited no longer exists",
            Self::CommentIdExhausted => "No more review comment IDs are available",
        })
    }
}

impl std::error::Error for SaveDraftError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotReplacementError {
    IdentityChanged {
        current: String,
        replacement: String,
    },
    InvalidData(SessionValidationError),
}

impl std::fmt::Display for SnapshotReplacementError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IdentityChanged {
                current,
                replacement,
            } => write!(
                formatter,
                "Cannot carry review anchors from snapshot {current} into {replacement}"
            ),
            Self::InvalidData(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for SnapshotReplacementError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionValidationError {
    DuplicateFileId(FileId),
    NonTextFileHasRows(FileId),
    DuplicateHunkId(HunkId),
    DuplicateLineId(LineId),
    RowBeforeHunk(LineId),
    UnknownViewedFile(FileId),
    DuplicateCommentId(CommentId),
    EmptyComment(CommentId),
}

impl std::fmt::Display for SessionValidationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Invalid review session data: {self:?}")
    }
}

impl std::error::Error for SessionValidationError {}

impl ReviewSession {
    pub fn new(
        snapshot: DiffSnapshot,
        mut review: ReviewState,
    ) -> Result<Self, SessionValidationError> {
        review.normalize_next_comment_id();
        validate_session_data(&snapshot, &review)?;
        let selected_file = snapshot.files.first().map(|file| file.id);
        Ok(Self {
            snapshot,
            review,
            selected_file,
            snapshot_stale: false,
        })
    }

    pub fn snapshot(&self) -> &DiffSnapshot {
        &self.snapshot
    }

    pub fn review(&self) -> &ReviewState {
        &self.review
    }

    pub fn selected_file_id(&self) -> Option<FileId> {
        self.selected_file
    }

    pub fn is_snapshot_stale(&self) -> bool {
        self.snapshot_stale
    }

    pub fn mark_snapshot_stale(&mut self) {
        self.snapshot_stale = true;
    }

    /// Reloads data for the same logical snapshot identity.
    ///
    /// Carrying snapshot-scoped IDs into a different identity would silently attach
    /// comments to unrelated lines, so callers must use a future explicit re-anchoring
    /// workflow for that transition.
    pub fn replace_snapshot(
        &mut self,
        snapshot: DiffSnapshot,
    ) -> Result<(), SnapshotReplacementError> {
        if snapshot.snapshot_id != self.snapshot.snapshot_id {
            return Err(SnapshotReplacementError::IdentityChanged {
                current: self.snapshot.snapshot_id.clone(),
                replacement: snapshot.snapshot_id,
            });
        }
        validate_session_data(&snapshot, &self.review)
            .map_err(SnapshotReplacementError::InvalidData)?;
        let previous_selection = self.selected_file;
        self.snapshot = snapshot;
        self.selected_file = previous_selection
            .filter(|id| self.snapshot.file(*id).is_some())
            .or_else(|| self.snapshot.files.first().map(|file| file.id));
        self.snapshot_stale = false;
        Ok(())
    }

    pub fn selected_file(&self) -> Option<&DiffFile> {
        self.selected_file.and_then(|id| self.snapshot.file(id))
    }

    pub fn file(&self, id: FileId) -> Option<&DiffFile> {
        self.snapshot.file(id)
    }

    pub fn select_file(&mut self, id: FileId) -> bool {
        if self.snapshot.file(id).is_none() {
            return false;
        }
        self.selected_file = Some(id);
        true
    }

    pub fn is_viewed(&self, id: FileId) -> bool {
        self.review.viewed.contains(&id)
    }

    pub fn set_viewed(&mut self, id: FileId, viewed: bool) -> bool {
        if self.snapshot.file(id).is_none() {
            return false;
        }
        self.review.set_viewed(id, viewed);
        true
    }

    pub fn toggle_selected_viewed(&mut self) -> Option<bool> {
        let id = self.selected_file?;
        let viewed = !self.is_viewed(id);
        self.review.set_viewed(id, viewed);
        Some(viewed)
    }

    pub fn select_next_unviewed_in(&mut self, order: &[FileId]) -> NextUnviewed {
        let Some(current) = self.selected_file else {
            return NextUnviewed::AllViewed;
        };
        let known_files: BTreeSet<_> = self.snapshot.files.iter().map(|file| file.id).collect();
        let mut seen = BTreeSet::new();
        let order: Vec<_> = order
            .iter()
            .copied()
            .filter(|id| known_files.contains(id) && seen.insert(*id))
            .collect();
        let current_position = order.iter().position(|id| *id == current);
        let skip = current_position.map_or(0, |position| position + 1);
        let take = if current_position.is_some() {
            order.len().saturating_sub(1)
        } else {
            order.len()
        };
        let next = order
            .iter()
            .cycle()
            .skip(skip)
            .take(take)
            .find(|id| !self.review.viewed.contains(id))
            .copied();

        if let Some(id) = next {
            self.selected_file = Some(id);
            NextUnviewed::Selected(id)
        } else if current_position.is_some() && !self.is_viewed(current) {
            NextUnviewed::CurrentRemainsUnviewed
        } else {
            NextUnviewed::AllViewed
        }
    }

    pub fn comments(&self) -> &[ReviewComment] {
        &self.review.comments
    }

    pub fn comment(&self, id: CommentId) -> Option<&ReviewComment> {
        self.review.comments.iter().find(|comment| comment.id == id)
    }

    pub fn comment_count_for(&self, id: FileId) -> usize {
        self.review.comment_count_for(id)
    }

    pub fn add_comment(&mut self, anchor: LineRange, body: &str) -> Option<CommentId> {
        self.file(anchor.file_id)
            .and_then(|file| file.normalized_bounds(anchor))?;
        self.review.add_comment(anchor, body)
    }

    pub fn update_comment(&mut self, id: CommentId, anchor: LineRange, body: &str) -> bool {
        let anchor_unchanged = self
            .comment(id)
            .is_some_and(|comment| comment.anchor == anchor);
        let valid_anchor = anchor_unchanged
            || self
                .file(anchor.file_id)
                .and_then(|file| file.normalized_bounds(anchor))
                .is_some();
        valid_anchor && self.review.update_comment(id, anchor, body)
    }

    pub fn save_draft(&mut self, draft: ReviewDraft) -> Result<SavedDraft, SaveDraftError> {
        match draft {
            ReviewDraft::New { anchor, body } => {
                if body.trim().is_empty() {
                    return Err(SaveDraftError::EmptyBody);
                }
                if !self.review.can_allocate_comment_id() {
                    return Err(SaveDraftError::CommentIdExhausted);
                }
                let id = self
                    .add_comment(anchor, &body)
                    .ok_or(SaveDraftError::InvalidAnchor)?;
                Ok(SavedDraft::Created(id))
            }
            ReviewDraft::Edit {
                comment_id,
                anchor,
                body,
            } => {
                if body.trim().is_empty() {
                    return Err(SaveDraftError::EmptyBody);
                }
                if self.comment(comment_id).is_none() {
                    return Err(SaveDraftError::MissingComment);
                }
                if !self.update_comment(comment_id, anchor, &body) {
                    return Err(SaveDraftError::InvalidAnchor);
                }
                Ok(SavedDraft::Updated(comment_id))
            }
        }
    }

    pub fn remove_comment(&mut self, id: CommentId) -> bool {
        let existed = self.comment(id).is_some();
        self.review.remove_comment(id);
        existed
    }

    pub fn extend_range(
        &self,
        current: LineRange,
        file_id: FileId,
        hunk_id: HunkId,
        line_id: LineId,
    ) -> Option<LineRange> {
        if current.file_id != file_id || current.hunk_id != hunk_id {
            return None;
        }
        let candidate = LineRange {
            end: line_id,
            ..current
        };
        self.file(file_id)
            .and_then(|file| file.normalized_bounds(candidate))
            .map(|_| candidate)
    }
}

fn validate_session_data(
    snapshot: &DiffSnapshot,
    review: &ReviewState,
) -> Result<(), SessionValidationError> {
    let mut file_ids = BTreeSet::new();
    let mut hunk_ids = BTreeSet::new();
    let mut line_ids = BTreeSet::new();
    for file in &snapshot.files {
        if !file_ids.insert(file.id) {
            return Err(SessionValidationError::DuplicateFileId(file.id));
        }
        if !file.content.is_text() && !file.rows.is_empty() {
            return Err(SessionValidationError::NonTextFileHasRows(file.id));
        }
        let mut active_hunk = None;
        for row in &file.rows {
            if !line_ids.insert(row.id) {
                return Err(SessionValidationError::DuplicateLineId(row.id));
            }
            if row.kind == LineKind::Hunk {
                if !hunk_ids.insert(row.hunk_id) {
                    return Err(SessionValidationError::DuplicateHunkId(row.hunk_id));
                }
                active_hunk = Some(row.hunk_id);
            } else if active_hunk != Some(row.hunk_id) {
                return Err(SessionValidationError::RowBeforeHunk(row.id));
            }
        }
    }

    if let Some(id) = review
        .viewed
        .iter()
        .copied()
        .find(|id| !file_ids.contains(id))
    {
        return Err(SessionValidationError::UnknownViewedFile(id));
    }

    let mut comment_ids = BTreeSet::new();
    for comment in &review.comments {
        if !comment_ids.insert(comment.id) {
            return Err(SessionValidationError::DuplicateCommentId(comment.id));
        }
        if comment.body.trim().is_empty() {
            return Err(SessionValidationError::EmptyComment(comment.id));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
