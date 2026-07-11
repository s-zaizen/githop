use super::*;

fn file() -> DiffFile {
    DiffFile {
        id: FileId(0),
        old_path: Some("src/lib.rs".into()),
        new_path: Some("src/lib.rs".into()),
        status: FileStatus::Modified,
        language: "rs",
        additions: 1,
        deletions: 1,
        rows: vec![
            DiffRow {
                id: LineId(1),
                hunk_id: HunkId(0),
                kind: LineKind::Context,
                old_line: Some(1),
                new_line: Some(1),
                text: "fn main() {".into(),
            },
            DiffRow {
                id: LineId(2),
                hunk_id: HunkId(0),
                kind: LineKind::Deleted,
                old_line: Some(2),
                new_line: None,
                text: "    old_call();".into(),
            },
            DiffRow {
                id: LineId(3),
                hunk_id: HunkId(0),
                kind: LineKind::Added,
                old_line: None,
                new_line: Some(2),
                text: "    println!(\"hi\");".into(),
            },
        ],
    }
}

#[test]
fn normalizes_reverse_ranges() {
    let range = LineRange {
        file_id: FileId(0),
        hunk_id: HunkId(0),
        start: LineId(3),
        end: LineId(1),
    };
    assert_eq!(file().normalized_bounds(range), Some((0, 2)));
    assert_eq!(
        file().line_spans(range),
        Some(LineSpans {
            old: Some((1, 2)),
            new: Some((1, 2)),
        })
    );
}

#[test]
fn accepts_a_visual_range_across_old_and_new_rows() {
    let range = LineRange {
        file_id: FileId(0),
        hunk_id: HunkId(0),
        start: LineId(2),
        end: LineId(3),
    };
    assert_eq!(file().normalized_bounds(range), Some((1, 2)));
    assert_eq!(
        file().line_spans(range),
        Some(LineSpans {
            old: Some((2, 2)),
            new: Some((2, 2)),
        })
    );
}

#[test]
fn ignores_blank_comments() {
    let mut review = ReviewState::with_next_comment_id(1);
    let anchor = LineRange::single(FileId(0), HunkId(0), LineId(1));
    assert_eq!(review.add_comment(anchor, "   "), None);
    assert!(review.comments.is_empty());
}

#[test]
fn updates_an_existing_comment() {
    let mut review = ReviewState::with_next_comment_id(1);
    let original = LineRange::single(FileId(0), HunkId(0), LineId(1));
    let updated = LineRange::single(FileId(0), HunkId(0), LineId(2));
    let id = review
        .add_comment(original, "original")
        .expect("non-empty comment is added");

    assert!(review.update_comment(id, updated, "  updated body  "));
    assert_eq!(review.comments[0].anchor, updated);
    assert_eq!(review.comments[0].body, "updated body");
}

#[test]
fn rejects_a_blank_comment_update_without_mutating_the_comment() {
    let mut review = ReviewState::with_next_comment_id(1);
    let original = LineRange::single(FileId(0), HunkId(0), LineId(1));
    let replacement = LineRange::single(FileId(0), HunkId(0), LineId(2));
    let id = review
        .add_comment(original, "original")
        .expect("non-empty comment is added");

    assert!(!review.update_comment(id, replacement, " \n\t "));
    assert_eq!(review.comments[0].anchor, original);
    assert_eq!(review.comments[0].body, "original");
}

#[test]
fn returns_false_when_updating_a_missing_comment() {
    let mut review = ReviewState::with_next_comment_id(1);
    let anchor = LineRange::single(FileId(0), HunkId(0), LineId(1));

    assert!(!review.update_comment(CommentId(99), anchor, "updated"));
    assert!(review.comments.is_empty());
}
