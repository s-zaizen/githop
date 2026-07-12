use super::*;
use crate::fixtures;
use crate::model::DiffContent;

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
fn validation_rejects_line_rows_on_non_text_content() {
    let (mut snapshot, review) = fixtures::demo();
    snapshot.files[0].content = DiffContent::Binary {
        old_bytes: Some(128),
        new_bytes: Some(256),
        old_digest: Some("old".into()),
        new_digest: Some("new".into()),
    };

    assert_eq!(
        ReviewSession::new(snapshot, review).err(),
        Some(SessionValidationError::NonTextFileHasRows(FileId(0)))
    );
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
    let order = [FileId(0), FileId(1), FileId(2), FileId(3)];
    assert_eq!(
        session.select_next_unviewed_in(&order),
        NextUnviewed::Selected(FileId(1))
    );
    for id in [FileId(0), FileId(2), FileId(3)] {
        assert!(session.set_viewed(id, true));
    }
    assert_eq!(
        session.select_next_unviewed_in(&order),
        NextUnviewed::CurrentRemainsUnviewed
    );
    assert!(session.set_viewed(FileId(1), true));
    assert_eq!(
        session.select_next_unviewed_in(&order),
        NextUnviewed::AllViewed
    );
}

#[test]
fn selects_next_unviewed_from_an_explicit_visible_order() {
    let mut session = session();

    assert_eq!(
        session.select_next_unviewed_in(&[FileId(0), FileId(3), FileId(2), FileId(1)]),
        NextUnviewed::Selected(FileId(3))
    );
}

#[test]
fn an_order_that_hides_current_selects_the_first_visible_unviewed_file() {
    let mut session = session();

    assert_eq!(
        session.select_next_unviewed_in(&[FileId(999), FileId(2), FileId(2)]),
        NextUnviewed::Selected(FileId(2))
    );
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
