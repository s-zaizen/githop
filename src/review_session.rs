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

    pub fn select_next_unviewed(&mut self) -> NextUnviewed {
        let Some(current) = self.selected_file else {
            return NextUnviewed::AllViewed;
        };
        let current_position = self.snapshot.file_position(current).unwrap_or(0);
        let next = self
            .snapshot
            .files
            .iter()
            .cycle()
            .skip(current_position + 1)
            .take(self.snapshot.files.len().saturating_sub(1))
            .find(|file| !self.review.viewed.contains(&file.id))
            .map(|file| file.id);

        if let Some(id) = next {
            self.selected_file = Some(id);
            NextUnviewed::Selected(id)
        } else if self.is_viewed(current) {
            NextUnviewed::AllViewed
        } else {
            NextUnviewed::CurrentRemainsUnviewed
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
mod tests {
    use super::*;
    use crate::fixtures;

    fn session() -> ReviewSession {
        let (snapshot, review) = fixtures::demo();
        ReviewSession::new(snapshot, review).expect("fixture session is valid")
    }

    #[test]
    fn starts_with_the_first_file_and_rejects_unknown_selection() {
        let mut session = session();
        assert_eq!(session.selected_file_id(), Some(FileId(0)));
        assert!(!session.select_file(FileId(999)));
        assert_eq!(session.selected_file_id(), Some(FileId(0)));
    }

    #[test]
    fn stale_state_belongs_to_the_immutable_review_session() {
        let mut session = session();
        assert!(!session.is_snapshot_stale());
        session.mark_snapshot_stale();
        assert!(session.is_snapshot_stale());
        let (replacement, _) = fixtures::demo();
        session
            .replace_snapshot(replacement)
            .expect("fixture keeps one snapshot identity");
        assert!(!session.is_snapshot_stale());
        assert_eq!(session.selected_file_id(), Some(FileId(0)));
    }

    #[test]
    fn rejects_carrying_snapshot_scoped_ids_into_another_identity() {
        let mut session = session();
        let original_id = session.snapshot().snapshot_id.clone();
        let (mut replacement, _) = fixtures::demo();
        replacement.snapshot_id = "different-generation".into();

        let error = session
            .replace_snapshot(replacement)
            .expect_err("identity change needs explicit re-anchoring");
        assert_eq!(
            error,
            SnapshotReplacementError::IdentityChanged {
                current: original_id.clone(),
                replacement: "different-generation".into(),
            }
        );
        assert_eq!(session.snapshot().snapshot_id, original_id);
    }

    #[test]
    fn rejects_invalid_same_identity_replacements_without_mutating_the_session() {
        let mut session = session();
        let original_file_count = session.snapshot().files.len();
        let (mut replacement, _) = fixtures::demo();
        replacement.files.push(replacement.files[0].clone());

        assert_eq!(
            session.replace_snapshot(replacement),
            Err(SnapshotReplacementError::InvalidData(
                SessionValidationError::DuplicateFileId(FileId(0))
            ))
        );
        assert_eq!(session.snapshot().files.len(), original_file_count);
    }

    #[test]
    fn selects_the_next_unviewed_file_without_looping_to_current() {
        let mut session = session();
        assert_eq!(
            session.select_next_unviewed(),
            NextUnviewed::Selected(FileId(1))
        );
        for id in [FileId(0), FileId(2), FileId(3)] {
            assert!(session.set_viewed(id, true));
        }
        assert_eq!(
            session.select_next_unviewed(),
            NextUnviewed::CurrentRemainsUnviewed
        );
        assert!(session.set_viewed(FileId(1), true));
        assert_eq!(session.select_next_unviewed(), NextUnviewed::AllViewed);
    }

    #[test]
    fn validates_comment_anchors_at_the_session_boundary() {
        let mut session = session();
        let file = session.file(FileId(0)).expect("fixture file");
        let valid = LineRange::single(file.id, file.rows[3].hunk_id, file.rows[3].id);
        let invalid = LineRange::single(file.id, file.rows[0].hunk_id, file.rows[0].id);

        assert!(session.add_comment(invalid, "hunk header").is_none());
        let id = session
            .add_comment(valid, "valid comment")
            .expect("valid anchor");
        assert!(session.comment(id).is_some());
        assert!(session.remove_comment(id));
        assert!(!session.remove_comment(id));
    }

    #[test]
    fn imported_comment_ids_advance_the_next_generated_id() {
        let (snapshot, seeded_review) = fixtures::demo();
        let imported = seeded_review.comments[0].clone();
        let mut review = ReviewState::default();
        review.comments.push(imported.clone());
        let mut session = ReviewSession::new(snapshot, review).expect("imported review is valid");

        let id = session
            .add_comment(imported.anchor, "next comment")
            .expect("valid comment");
        assert_eq!(id, CommentId(imported.id.0 + 1));
    }

    #[test]
    fn validation_boundary_rejects_each_structural_invariant_violation() {
        let (base_snapshot, base_review) = fixtures::demo();
        let mut cases = Vec::new();

        let mut snapshot = base_snapshot.clone();
        snapshot.files.push(snapshot.files[0].clone());
        cases.push((
            snapshot,
            base_review.clone(),
            SessionValidationError::DuplicateFileId(FileId(0)),
        ));

        let mut snapshot = base_snapshot.clone();
        snapshot.files[0].rows[11].hunk_id = snapshot.files[0].rows[0].hunk_id;
        cases.push((
            snapshot,
            base_review.clone(),
            SessionValidationError::DuplicateHunkId(HunkId(0)),
        ));

        let mut snapshot = base_snapshot.clone();
        snapshot.files[0].rows[1].id = snapshot.files[0].rows[0].id;
        cases.push((
            snapshot,
            base_review.clone(),
            SessionValidationError::DuplicateLineId(LineId(0)),
        ));

        let mut snapshot = base_snapshot.clone();
        snapshot.files[0].rows[0].kind = LineKind::Context;
        cases.push((
            snapshot,
            base_review.clone(),
            SessionValidationError::RowBeforeHunk(LineId(0)),
        ));

        let mut review = base_review.clone();
        review.viewed.insert(FileId(999));
        cases.push((
            base_snapshot.clone(),
            review,
            SessionValidationError::UnknownViewedFile(FileId(999)),
        ));

        let mut review = base_review.clone();
        review.comments.push(review.comments[0].clone());
        cases.push((
            base_snapshot.clone(),
            review,
            SessionValidationError::DuplicateCommentId(CommentId(1)),
        ));

        let mut review = base_review.clone();
        review.comments[0].body = "  ".into();
        cases.push((
            base_snapshot,
            review,
            SessionValidationError::EmptyComment(CommentId(1)),
        ));

        for (snapshot, review, expected) in cases {
            assert_eq!(ReviewSession::new(snapshot, review).err(), Some(expected));
        }
    }

    #[test]
    fn comment_id_exhaustion_is_reported_explicitly() {
        let (snapshot, _) = fixtures::demo();
        let mut exhausted = ReviewSession::new(
            snapshot.clone(),
            ReviewState::with_next_comment_id(u64::MAX),
        )
        .expect("an exhausted review remains readable");
        let file = exhausted.file(FileId(0)).expect("fixture file");
        let anchor = LineRange::single(file.id, file.rows[1].hunk_id, file.rows[1].id);
        assert_eq!(
            exhausted.save_draft(ReviewDraft::New {
                anchor,
                body: "cannot allocate".into(),
            }),
            Err(SaveDraftError::CommentIdExhausted)
        );

        let review = ReviewState::with_next_comment_id(u64::MAX - 1);
        let mut session = ReviewSession::new(snapshot, review).expect("one comment ID remains");
        let file = session.file(FileId(0)).expect("fixture file");
        let anchor = LineRange::single(file.id, file.rows[1].hunk_id, file.rows[1].id);

        assert_eq!(
            session.save_draft(ReviewDraft::New {
                anchor,
                body: "last available comment".into(),
            }),
            Ok(SavedDraft::Created(CommentId(u64::MAX - 1)))
        );
        assert_eq!(
            session.save_draft(ReviewDraft::New {
                anchor,
                body: "one too many".into(),
            }),
            Err(SaveDraftError::CommentIdExhausted)
        );

        let (replacement, _) = fixtures::demo();
        session
            .replace_snapshot(replacement)
            .expect("ID exhaustion does not block same-identity reload");
    }

    #[test]
    fn edits_the_body_of_an_outdated_comment_without_dropping_its_anchor() {
        let (snapshot, mut review) = fixtures::demo();
        let comment_id = review.comments[0].id;
        review.comments[0].anchor.start = LineId(usize::MAX);
        review.comments[0].anchor.end = LineId(usize::MAX);
        let outdated_anchor = review.comments[0].anchor;
        let mut session = ReviewSession::new(snapshot, review).expect("stale comments are valid");

        assert_eq!(
            session.save_draft(ReviewDraft::Edit {
                comment_id,
                anchor: outdated_anchor,
                body: "updated stale feedback".into(),
            }),
            Ok(SavedDraft::Updated(comment_id))
        );
        let saved = session.comment(comment_id).expect("saved comment");
        assert_eq!(saved.anchor, outdated_anchor);
        assert_eq!(saved.body, "updated stale feedback");
    }

    #[test]
    fn rejects_reanchoring_an_edit_to_an_invalid_range() {
        let mut session = session();
        let comment_id = session.comments()[0].id;
        let invalid = LineRange::single(FileId(0), HunkId(0), LineId(usize::MAX));

        assert_eq!(
            session.save_draft(ReviewDraft::Edit {
                comment_id,
                anchor: invalid,
                body: "do not move me".into(),
            }),
            Err(SaveDraftError::InvalidAnchor)
        );
    }

    #[test]
    fn extends_ranges_only_inside_the_origin_hunk() {
        let session = session();
        let file = session.file(FileId(0)).expect("fixture file");
        let start = LineRange::single(file.id, file.rows[3].hunk_id, file.rows[3].id);

        assert_eq!(
            session.extend_range(start, file.id, file.rows[5].hunk_id, file.rows[5].id),
            Some(LineRange {
                end: file.rows[5].id,
                ..start
            })
        );
        assert_eq!(
            session.extend_range(start, file.id, file.rows[12].hunk_id, file.rows[12].id),
            None
        );
    }
}
