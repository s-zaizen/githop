use super::*;

fn file() -> DiffFile {
    DiffFile {
        id: FileId(0),
        old_path: Some("src/lib.rs".into()),
        new_path: Some("src/lib.rs".into()),
        status: FileStatus::Modified,
        content: DiffContent::Text,
        old_mode: Some(0o100644),
        new_mode: Some(0o100644),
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
                missing_newline: false,
            },
            DiffRow {
                id: LineId(2),
                hunk_id: HunkId(0),
                kind: LineKind::Deleted,
                old_line: Some(2),
                new_line: None,
                text: "    old_call();".into(),
                missing_newline: false,
            },
            DiffRow {
                id: LineId(3),
                hunk_id: HunkId(0),
                kind: LineKind::Added,
                old_line: None,
                new_line: Some(2),
                text: "    println!(\"hi\");".into(),
                missing_newline: false,
            },
        ],
    }
}

#[test]
fn repository_paths_preserve_unicode_and_escape_controls_and_backslashes() {
    let path = RepoPath::from_git_bytes("src/日本語\\name\n\u{202e}.rs");

    assert_eq!(path.as_bytes(), "src/日本語\\name\n\u{202e}.rs".as_bytes());
    assert_eq!(path.display(), "src/日本語\\\\name\\x0A\\u{202E}.rs");
    assert_eq!(
        RepoPath::from("src/lib.rs"),
        RepoPath::from_git_bytes(b"src/lib.rs")
    );
    assert_eq!(
        RepoPath::from(String::from("src/owned.rs")),
        RepoPath::from_git_bytes(b"src/owned.rs")
    );
}

#[test]
fn repository_path_display_is_collision_safe_for_invalid_bytes() {
    let invalid = RepoPath::from_git_bytes(b"src/bad\xFF.rs");
    let literal_escape = RepoPath::from_git_bytes(br"src/bad\xFF.rs");

    assert_eq!(invalid.as_bytes(), b"src/bad\xFF.rs");
    assert_eq!(invalid.display(), "src/bad\\xFF.rs");
    assert_eq!(literal_escape.display(), "src/bad\\\\xFF.rs");
    assert_ne!(invalid.display(), literal_escape.display());
}

#[test]
fn file_status_and_non_text_content_expose_semantic_descriptions() {
    assert!(DiffContent::Text.is_text());
    assert_eq!(DiffContent::Text.non_text_description(), None);

    let binary = DiffContent::Binary {
        old_bytes: Some(12),
        new_bytes: None,
        old_digest: Some("old".into()),
        new_digest: None,
    };
    assert!(!binary.is_text());
    assert_eq!(
        binary.non_text_description().as_deref(),
        Some("Binary content (old: 12 bytes, new: missing)")
    );

    let too_large = DiffContent::TooLarge {
        old_bytes: Some(99),
        new_bytes: Some(120),
        limit: 100,
    };
    assert_eq!(
        too_large.non_text_description().as_deref(),
        Some("Content exceeds the 100-byte diff limit (old: 99 bytes, new: 120 bytes)")
    );
    assert_eq!(
        DiffContent::Unsupported {
            reason: "unmerged index".into(),
        }
        .non_text_description()
        .as_deref(),
        Some("unmerged index")
    );

    assert_eq!(
        DiffContent::Symlink {
            old_target: Some(b"old\n".to_vec()),
            new_target: Some(b"new\xFF".to_vec()),
        }
        .non_text_description()
        .as_deref(),
        Some("Symbolic link target changed (old: old\\x0A, new: new\\xFF)")
    );
    assert_eq!(
        DiffContent::Submodule {
            old_oid: Some("abc123".into()),
            new_oid: None,
        }
        .non_text_description()
        .as_deref(),
        Some("Submodule change (old: abc123; working-tree commit not inspected)")
    );
}

#[test]
fn selectable_rows_require_text_content_and_a_non_hunk_row() {
    let mut file = file();
    assert!(file.has_selectable_rows());

    file.rows.clear();
    assert!(!file.has_selectable_rows());

    file.rows.push(DiffRow {
        id: LineId(4),
        hunk_id: HunkId(0),
        kind: LineKind::Hunk,
        old_line: None,
        new_line: None,
        text: "@@ -0,0 +1 @@".into(),
        missing_newline: false,
    });
    assert!(!file.has_selectable_rows());

    file.content = DiffContent::Binary {
        old_bytes: None,
        new_bytes: Some(0),
        old_digest: None,
        new_digest: None,
    };
    file.rows[0].kind = LineKind::Added;
    assert!(!file.has_selectable_rows());
}

#[test]
fn file_mode_change_is_reported_only_when_both_modes_differ() {
    let mut file = file();
    assert_eq!(file.mode_change(), None);

    file.new_mode = Some(0o100755);
    assert_eq!(file.mode_change(), Some((0o100644, 0o100755)));

    file.old_mode = None;
    assert_eq!(file.mode_change(), None);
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
