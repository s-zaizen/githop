use super::*;
use crate::fixtures;
use crate::model::ReviewState;

fn session() -> ReviewSession {
    let (snapshot, review) = fixtures::demo();
    ReviewSession::new(snapshot, review).expect("fixture session")
}

#[test]
fn groups_files_under_their_full_immediate_parent_path() {
    let panel = ChangedFilesPanel::default();
    let session = session();
    let projection = panel.project(&session);

    assert_eq!(projection.ordered_file_ids(), ids(&[3, 2, 1, 0]));
    assert_eq!(
        outline_rows(&projection),
        vec![
            "G:perf/generated/reviews",
            "F:large_virtualized_diff_fixture.rs#3",
            "G:src",
            "F:legacy_export.rs#2",
            "F:markdown.rs#1",
            "F:review.rs#0",
        ]
    );
}

#[test]
fn root_files_are_top_level_leaves_without_a_synthetic_root_group() {
    let (mut snapshot, _) = fixtures::demo();
    snapshot.files.truncate(2);
    snapshot.files[0].old_path = Some("README.md".into());
    snapshot.files[0].new_path = Some("README.md".into());
    let session = ReviewSession::new(snapshot, ReviewState::default()).expect("valid session");
    let projection = ChangedFilesPanel::default().project(&session);

    assert_eq!(
        outline_rows(&projection),
        vec!["F:README.md#0", "G:src", "F:markdown.rs#1"]
    );
}

#[test]
fn sibling_directories_get_separate_full_path_groups() {
    let (mut snapshot, _) = fixtures::demo();
    snapshot.files.truncate(2);
    snapshot.files[0].old_path = Some("a/b/one.rs".into());
    snapshot.files[0].new_path = Some("a/b/one.rs".into());
    snapshot.files[1].new_path = Some("a/c/two.rs".into());
    let session = ReviewSession::new(snapshot, ReviewState::default()).expect("valid session");
    let projection = ChangedFilesPanel::default().project(&session);

    assert_eq!(
        outline_rows(&projection),
        vec!["G:a/b", "F:one.rs#0", "G:a/c", "F:two.rs#1"]
    );
}

#[test]
fn files_with_the_same_parent_stay_in_one_group_around_nested_paths() {
    let (mut snapshot, _) = fixtures::demo();
    snapshot.files.truncate(3);
    snapshot.files[0].old_path = Some("a/one.rs".into());
    snapshot.files[0].new_path = Some("a/one.rs".into());
    snapshot.files[1].old_path = Some("a/sub/two.rs".into());
    snapshot.files[1].new_path = Some("a/sub/two.rs".into());
    snapshot.files[2].old_path = Some("a/three.rs".into());
    snapshot.files[2].new_path = Some("a/three.rs".into());
    let session = ReviewSession::new(snapshot, ReviewState::default()).expect("valid session");

    assert_eq!(
        outline_rows(&ChangedFilesPanel::default().project(&session)),
        vec!["G:a", "F:one.rs#0", "F:three.rs#2", "G:a/sub", "F:two.rs#1"]
    );
}

#[test]
fn deeply_nested_file_uses_one_parent_path_group() {
    let (mut snapshot, _) = fixtures::demo();
    snapshot.files.truncate(1);
    snapshot.files[0].old_path = Some("sample/ui/src/views/settings/profile/page.rs".into());
    snapshot.files[0].new_path = Some("sample/ui/src/views/settings/profile/page.rs".into());
    let session = ReviewSession::new(snapshot, ReviewState::default()).expect("valid session");

    assert_eq!(
        outline_rows(&ChangedFilesPanel::default().project(&session)),
        vec!["G:sample/ui/src/views/settings/profile", "F:page.rs#0"]
    );
}

#[test]
fn raw_git_path_and_file_id_make_ordering_deterministic() {
    let (mut snapshot, _) = fixtures::demo();
    snapshot.files.truncate(2);
    snapshot.files[0].new_path = Some(RepoPath::from_git_bytes(b"src/\xFF.rs"));
    snapshot.files[1].new_path = Some(RepoPath::from_git_bytes(br"src/\xFF.rs"));
    let session = ReviewSession::new(snapshot, ReviewState::default()).expect("valid session");
    let panel = ChangedFilesPanel::default();

    assert_eq!(panel.project(&session).ordered_file_ids(), ids(&[1, 0]));

    let (mut snapshot, _) = fixtures::demo();
    snapshot.files.truncate(2);
    snapshot.files[0].new_path = Some("same/path.rs".into());
    snapshot.files[1].new_path = Some("same/path.rs".into());
    let session = ReviewSession::new(snapshot, ReviewState::default()).expect("valid session");
    assert_eq!(panel.project(&session).ordered_file_ids(), ids(&[0, 1]));
}

#[test]
fn hide_viewed_and_path_search_report_the_union_of_hidden_files() {
    let mut session = session();
    assert!(session.set_viewed(FileId(0), true));
    assert!(session.set_viewed(FileId(1), true));
    let mut panel = ChangedFilesPanel::default();
    panel.set_hide_viewed(true);

    let projection = panel.project(&session);
    assert_eq!(projection.path_matches, 4);
    assert_eq!(projection.hidden_by_filter, 2);
    assert_eq!(projection.ordered_file_ids(), ids(&[3, 2]));

    panel.set_filter("MARKDOWN".into());
    let projection = panel.project(&session);
    assert_eq!(projection.path_matches, 1);
    assert_eq!(projection.hidden_by_filter, 4);
    assert!(projection.ordered_file_ids().is_empty());
}

#[test]
fn clearing_repository_search_preserves_hide_viewed_preference() {
    let mut panel = ChangedFilesPanel::default();
    panel.set_filter("old search".into());
    panel.set_hide_viewed(true);

    panel.clear_search();

    assert_eq!(panel.filter(), "");
    assert!(panel.hide_viewed());
}

#[test]
fn filters_never_mutate_selection_review_or_comments() {
    let mut panel = ChangedFilesPanel::default();
    panel.set_filter("src".into());
    panel.set_hide_viewed(true);
    let session = session();
    let selected = session.selected_file_id();
    let viewed = session.review().viewed.clone();
    let comments: Vec<_> = session
        .comments()
        .iter()
        .map(|comment| (comment.id, comment.body.clone()))
        .collect();

    let _ = panel.project(&session);

    assert_eq!(session.selected_file_id(), selected);
    assert_eq!(session.review().viewed, viewed);
    assert_eq!(
        session
            .comments()
            .iter()
            .map(|comment| (comment.id, comment.body.clone()))
            .collect::<Vec<_>>(),
        comments
    );
}

#[test]
fn viewed_progress_reports_the_completed_and_total_counts() {
    assert_eq!(viewed_progress(9_999, 10_000, false), "Viewed 9999/10000");
    assert_eq!(viewed_progress(9_999, 10_000, true), "✓ 9999");
}

fn ids(values: &[usize]) -> Vec<FileId> {
    values.iter().copied().map(FileId).collect()
}

fn outline_rows(projection: &FileProjection<'_>) -> Vec<String> {
    projection
        .outline
        .iter()
        .map(|row| match row {
            OutlineRow::DirectoryGroup { path } => {
                format!("G:{}", path.display())
            }
            OutlineRow::File { file, label } => {
                format!("F:{label}#{}", file.id.0)
            }
        })
        .collect()
}
