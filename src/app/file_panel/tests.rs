use super::*;
use crate::fixtures;
use crate::model::ReviewState;

fn session() -> ReviewSession {
    let (snapshot, review) = fixtures::demo();
    ReviewSession::new(snapshot, review).expect("fixture session")
}

#[test]
fn defaults_to_one_flat_raw_path_order() {
    let panel = ChangedFilesPanel::default();
    let session = session();
    let projection = panel.project(&session);

    assert_eq!(projection.visible_file_ids(), ids(&[3, 2, 1, 0]));
    assert_eq!(
        projection
            .files
            .iter()
            .map(|file| file.status.badge())
            .collect::<Vec<_>>(),
        vec!["M", "D", "A", "M"]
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

    assert_eq!(panel.project(&session).visible_file_ids(), ids(&[1, 0]));

    let (mut snapshot, _) = fixtures::demo();
    snapshot.files.truncate(2);
    snapshot.files[0].new_path = Some("same/path.rs".into());
    snapshot.files[1].new_path = Some("same/path.rs".into());
    let session = ReviewSession::new(snapshot, ReviewState::default()).expect("valid session");
    assert_eq!(panel.project(&session).visible_file_ids(), ids(&[0, 1]));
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
    assert_eq!(projection.visible_file_ids(), ids(&[3, 2]));

    panel.set_filter("MARKDOWN".into());
    let projection = panel.project(&session);
    assert_eq!(projection.path_matches, 1);
    assert_eq!(projection.hidden_by_filter, 4);
    assert_eq!(
        panel.navigation(&session),
        FileNavigation::AllMatchingViewed
    );
}

#[test]
fn navigation_distinguishes_no_path_matches_from_viewed_matches() {
    let mut panel = ChangedFilesPanel::default();
    let mut session = session();

    panel.set_filter("not present".into());
    assert_eq!(panel.navigation(&session), FileNavigation::NoPathMatches);

    panel.set_filter(String::new());
    for id in ids(&[0, 1, 2, 3]) {
        assert!(session.set_viewed(id, true));
    }
    panel.set_hide_viewed(true);
    assert_eq!(
        panel.navigation(&session),
        FileNavigation::AllMatchingViewed
    );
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
fn compact_progress_uses_the_adjacent_total_badge_instead_of_repeating_the_total() {
    assert_eq!(viewed_progress(9_999, 10_000, true), "✓ 9999");
    assert_eq!(viewed_progress(9_999, 10_000, false), "Viewed 9999/10000");
}

fn ids(values: &[usize]) -> Vec<FileId> {
    values.iter().copied().map(FileId).collect()
}
