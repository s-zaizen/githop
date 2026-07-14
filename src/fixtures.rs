use crate::model::{
    DiffContent, DiffFile, DiffRow, DiffSnapshot, FileId, FileStatus, HunkId, LineId, LineKind,
    LineRange, ReviewState,
};

pub fn demo() -> (DiffSnapshot, ReviewState) {
    let mut ids = Ids::default();
    let review_file = modified_review_file(FileId(0), &mut ids);
    let markdown_file = added_markdown_file(FileId(1), &mut ids);
    let legacy_file = deleted_legacy_file(FileId(2), &mut ids);
    let stress_file = stress_file(FileId(3), &mut ids);

    let seed_anchor = LineRange::single(FileId(0), HunkId(0), review_file.rows[4].id);
    let mut review = ReviewState::with_next_comment_id(1);
    review.add_comment(
        seed_anchor,
        "エラーを握り潰さず、呼び出し元へ返す設計にしてください。",
    );

    (
        DiffSnapshot {
            repository: "demo/githop".into(),
            from_label: "main @ a1b2c3d".into(),
            to_label: "Working Tree".into(),
            snapshot_id: "diff:7e51c9a".into(),
            files: vec![review_file, markdown_file, legacy_file, stress_file],
        },
        review,
    )
}

#[derive(Default)]
struct Ids {
    next_line: usize,
}

impl Ids {
    fn line(&mut self) -> LineId {
        let id = LineId(self.next_line);
        self.next_line += 1;
        id
    }

    fn row(
        &mut self,
        hunk_id: HunkId,
        kind: LineKind,
        old_line: Option<u32>,
        new_line: Option<u32>,
        text: impl Into<String>,
    ) -> DiffRow {
        DiffRow {
            id: self.line(),
            hunk_id,
            kind,
            old_line,
            new_line,
            text: text.into(),
            missing_newline: false,
        }
    }
}

fn modified_review_file(id: FileId, ids: &mut Ids) -> DiffFile {
    let h0 = HunkId(0);
    let h1 = HunkId(1);
    let rows = vec![
        ids.row(h0, LineKind::Hunk, None, None, "@@ -1,7 +1,10 @@"),
        ids.row(
            h0,
            LineKind::Context,
            Some(1),
            Some(1),
            "use crate::model::DiffSnapshot;",
        ),
        ids.row(h0, LineKind::Context, Some(2), Some(2), ""),
        ids.row(
            h0,
            LineKind::Deleted,
            Some(3),
            None,
            "pub fn render_review(snapshot: &DiffSnapshot) -> String {",
        ),
        ids.row(
            h0,
            LineKind::Added,
            None,
            Some(3),
            "pub fn render_review(snapshot: &DiffSnapshot) -> Result<String, ReviewError> {",
        ),
        ids.row(
            h0,
            LineKind::Added,
            None,
            Some(4),
            "    validate(snapshot)?;",
        ),
        ids.row(
            h0,
            LineKind::Context,
            Some(4),
            Some(5),
            "    let mut output = String::new();",
        ),
        ids.row(
            h0,
            LineKind::Context,
            Some(5),
            Some(6),
            "    // 表示したsnapshotだけをMarkdownへ変換する",
        ),
        ids.row(h0, LineKind::Deleted, Some(6), None, "    output"),
        ids.row(h0, LineKind::Added, None, Some(7), "    Ok(output)"),
        ids.row(h0, LineKind::Context, Some(7), Some(8), "}"),
        ids.row(h1, LineKind::Hunk, None, None, "@@ -24,3 +27,7 @@"),
        ids.row(
            h1,
            LineKind::Context,
            Some(24),
            Some(27),
            "fn validate(snapshot: &DiffSnapshot) -> Result<(), ReviewError> {",
        ),
        ids.row(
            h1,
            LineKind::Deleted,
            Some(25),
            None,
            "    assert!(!snapshot.files.is_empty());",
        ),
        ids.row(
            h1,
            LineKind::Added,
            None,
            Some(28),
            "    if snapshot.files.is_empty() {",
        ),
        ids.row(
            h1,
            LineKind::Added,
            None,
            Some(29),
            "        return Err(ReviewError::EmptySnapshot);",
        ),
        ids.row(h1, LineKind::Added, None, Some(30), "    }"),
        ids.row(h1, LineKind::Context, Some(26), Some(31), "    Ok(())"),
        ids.row(h1, LineKind::Context, Some(27), Some(32), "}"),
    ];
    DiffFile {
        id,
        old_path: Some("src/review.rs".into()),
        new_path: Some("src/review.rs".into()),
        status: FileStatus::Modified,
        content: DiffContent::Text,
        old_mode: Some(0o100644),
        new_mode: Some(0o100644),
        language: "rs",
        additions: 6,
        deletions: 3,
        rows,
    }
}

fn added_markdown_file(id: FileId, ids: &mut Ids) -> DiffFile {
    let hunk = HunkId(2);
    let rows = vec![
        ids.row(hunk, LineKind::Hunk, None, None, "@@ -0,0 +1,8 @@"),
        ids.row(
            hunk,
            LineKind::Added,
            None,
            Some(1),
            "pub fn heading(title: &str) -> String {",
        ),
        ids.row(
            hunk,
            LineKind::Added,
            None,
            Some(2),
            "    format!(\"## {title}\\n\")",
        ),
        ids.row(hunk, LineKind::Added, None, Some(3), "}"),
        ids.row(hunk, LineKind::Added, None, Some(4), ""),
        ids.row(
            hunk,
            LineKind::Added,
            None,
            Some(5),
            "pub fn fenced(language: &str, body: &str) -> String {",
        ),
        ids.row(
            hunk,
            LineKind::Added,
            None,
            Some(6),
            "    let fence = \"```\";",
        ),
        ids.row(
            hunk,
            LineKind::Added,
            None,
            Some(7),
            "    format!(\"{fence}{language}\\n{body}\\n{fence}\\n\")",
        ),
        ids.row(hunk, LineKind::Added, None, Some(8), "}"),
    ];
    DiffFile {
        id,
        old_path: None,
        new_path: Some("src/markdown.rs".into()),
        status: FileStatus::Added,
        content: DiffContent::Text,
        old_mode: None,
        new_mode: Some(0o100644),
        language: "rs",
        additions: 8,
        deletions: 0,
        rows,
    }
}

fn deleted_legacy_file(id: FileId, ids: &mut Ids) -> DiffFile {
    let hunk = HunkId(3);
    let rows = vec![
        ids.row(hunk, LineKind::Hunk, None, None, "@@ -1,5 +0,0 @@"),
        ids.row(
            hunk,
            LineKind::Deleted,
            Some(1),
            None,
            "pub fn export_everything(diff: &str) -> String {",
        ),
        ids.row(
            hunk,
            LineKind::Deleted,
            Some(2),
            None,
            "    // The old exporter copied the entire diff.",
        ),
        ids.row(
            hunk,
            LineKind::Deleted,
            Some(3),
            None,
            "    diff.to_owned()",
        ),
        ids.row(hunk, LineKind::Deleted, Some(4), None, "}"),
        ids.row(hunk, LineKind::Deleted, Some(5), None, ""),
    ];
    DiffFile {
        id,
        old_path: Some("src/legacy_export.rs".into()),
        new_path: None,
        status: FileStatus::Deleted,
        content: DiffContent::Text,
        old_mode: Some(0o100644),
        new_mode: None,
        language: "rs",
        additions: 0,
        deletions: 5,
        rows,
    }
}

fn stress_file(id: FileId, ids: &mut Ids) -> DiffFile {
    const ROWS: usize = 12_000;
    const ADDITIONS: usize = ROWS / 97;
    const OLD_ROWS: usize = ROWS - ADDITIONS;
    let hunk = HunkId(4);
    let mut rows = Vec::with_capacity(ROWS + 1);
    rows.push(ids.row(
        hunk,
        LineKind::Hunk,
        None,
        None,
        format!("@@ -1,{OLD_ROWS} +1,{ROWS} @@ virtualization fixture"),
    ));
    let mut old_line_number = 0_u32;
    for line in 1..=ROWS {
        let new_line_number = u32::try_from(line).expect("fixture line count fits in u32");
        let kind = if line % 97 == 0 {
            LineKind::Added
        } else {
            LineKind::Context
        };
        let old_line = (kind == LineKind::Context).then(|| {
            old_line_number += 1;
            old_line_number
        });
        rows.push(ids.row(
            hunk,
            kind,
            old_line,
            Some(new_line_number),
            format!("pub const VALUE_{line}: usize = {line};"),
        ));
    }
    DiffFile {
        id,
        old_path: Some("perf/generated/reviews/large_virtualized_diff_fixture.rs".into()),
        new_path: Some("perf/generated/reviews/large_virtualized_diff_fixture.rs".into()),
        status: FileStatus::Modified,
        content: DiffContent::Text,
        old_mode: Some(0o100644),
        new_mode: Some(0o100644),
        language: "rs",
        additions: ADDITIONS,
        deletions: 0,
        rows,
    }
}
