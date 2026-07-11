use crate::{fixtures, model::LineRange};

use super::*;

#[test]
fn exports_a_deterministic_self_contained_review() {
    let (snapshot, review) = fixtures::demo();
    let exporter = MarkdownExporter::default();
    let markdown = exporter.render(&snapshot, &review);
    assert_eq!(
        exporter.context_lines(),
        MarkdownExporter::DEFAULT_CONTEXT_LINES
    );
    assert!(markdown.contains("# githop local review"));
    assert!(markdown.contains("### C001 — `src/review.rs`"));
    assert!(markdown.contains("- New line: 3"));
    assert!(!markdown.contains("- Old line:"));
    assert!(markdown.contains("エラーを握り潰さず"));
    assert!(markdown.contains("```diff"));
    assert!(markdown.contains("+pub fn render_review"));
}

#[test]
fn grows_fences_around_backticks() {
    let body = "A code fence: ```rust";
    let result = fenced("text", body);
    assert!(result.starts_with("````text\n"));
    assert!(result.ends_with("````\n"));
}

#[test]
fn pads_inline_code_that_starts_or_ends_with_backticks() {
    assert_eq!(inline_code("`revision`"), "`` `revision` ``");
}

#[test]
fn preserves_comments_with_invalid_anchors() {
    let (snapshot, mut review) = fixtures::demo();
    review.comments[0].anchor = LineRange {
        file_id: review.comments[0].anchor.file_id,
        hunk_id: review.comments[0].anchor.hunk_id,
        start: crate::model::LineId(usize::MAX),
        end: crate::model::LineId(usize::MAX),
    };
    let markdown = MarkdownExporter::default().render(&snapshot, &review);
    assert!(markdown.contains("### C001"));
    assert!(markdown.contains("- Anchor: outdated"));
    assert!(markdown.contains("エラーを握り潰さず"));
    assert!(markdown.contains("<outdated anchor>"));
}

#[test]
fn exports_mixed_visual_ranges_with_old_and_new_line_spans() {
    let (snapshot, mut review) = fixtures::demo();
    let file = snapshot
        .file(crate::model::FileId(0))
        .expect("fixture file");
    let anchor = LineRange {
        file_id: file.id,
        hunk_id: file.rows[3].hunk_id,
        start: file.rows[4].id,
        end: file.rows[3].id,
    };
    review.comments.clear();
    review
        .add_comment(anchor, "Review the complete replacement")
        .expect("non-empty comment is added");

    let exporter = MarkdownExporter::default();
    let markdown = exporter.render(&snapshot, &review);

    assert!(!markdown.contains("- Side:"));
    assert!(markdown.contains("- Old line: 3"));
    assert!(markdown.contains("- New line: 3"));
    assert!(markdown.contains("-pub fn render_review"));
    assert!(markdown.contains("+pub fn render_review"));

    let excerpt = MarkdownExporter::new(0).render_diff_excerpt(file, anchor);
    assert!(excerpt.contains("-pub fn render_review"));
    assert!(excerpt.contains("+pub fn render_review"));
}

#[test]
fn exports_pure_old_ranges_with_explicit_old_line_metadata() {
    let (snapshot, mut review) = fixtures::demo();
    let file = snapshot
        .file(crate::model::FileId(0))
        .expect("fixture file");
    let anchor = LineRange::single(file.id, file.rows[3].hunk_id, file.rows[3].id);
    review.comments.clear();
    review
        .add_comment(anchor, "Review the removed line")
        .expect("non-empty comment is added");

    let markdown = MarkdownExporter::default().render(&snapshot, &review);

    assert!(markdown.contains("- Old line: 3"));
    assert!(!markdown.contains("- New line:"));
}

#[test]
fn exports_every_available_span_for_context_and_changed_rows() {
    let (snapshot, mut review) = fixtures::demo();
    let file = snapshot
        .file(crate::model::FileId(0))
        .expect("fixture file");
    let anchor = LineRange {
        file_id: file.id,
        hunk_id: file.rows[2].hunk_id,
        start: file.rows[2].id,
        end: file.rows[3].id,
    };
    review.comments.clear();
    review
        .add_comment(anchor, "Review context and deletion")
        .expect("non-empty comment is added");

    let markdown = MarkdownExporter::default().render(&snapshot, &review);

    assert!(markdown.contains("- Old lines: 2-3"));
    assert!(markdown.contains("- New line: 2"));
}

#[test]
fn uses_the_configured_number_of_context_lines() {
    let (snapshot, review) = fixtures::demo();

    let compact = MarkdownExporter::new(0).render(&snapshot, &review);
    let default = MarkdownExporter::default().render(&snapshot, &review);

    assert!(!compact.contains("+    validate(snapshot)?;"));
    assert!(default.contains("+    validate(snapshot)?;"));
}
