use super::*;

#[test]
fn cancelled_picker_returns_to_idle() {
    let mut load = RepositoryLoad::default();
    let generation = load.begin_pick();

    assert_eq!(
        load.folder_selected(generation, None, false),
        FolderSelection::Cancelled
    );
    assert_eq!(load.view(), LoadView::Idle);
}

#[test]
fn stale_picker_and_load_results_are_ignored() {
    let mut load = RepositoryLoad::default();
    let stale = load.begin_pick();
    let current = load.begin_pick();

    assert_eq!(
        load.folder_selected(stale, Some(PathBuf::from("stale")), false),
        FolderSelection::Ignored
    );
    assert_eq!(load.current_generation(), Some(current));
    assert!(!load.finish(stale));
}

#[test]
fn confirmation_preserves_the_original_generation() {
    let mut load = RepositoryLoad::default();
    let generation = load.begin_pick();
    let path = PathBuf::from("repo");

    assert_eq!(
        load.folder_selected(generation, Some(path.clone()), true),
        FolderSelection::Confirm
    );
    assert_eq!(load.confirm(), Some((generation, path.clone())));
    assert_eq!(load.view(), LoadView::Loading { path: &path });
}

#[test]
fn failure_keeps_the_path_for_retry() {
    let mut load = RepositoryLoad::default();
    let path = PathBuf::from("repo");
    let FolderSelection::Load { generation, .. } = load.begin_reload(path.clone(), false) else {
        panic!("reload should start");
    };

    assert!(load.fail(generation, "not a repository"));
    assert_eq!(
        load.view(),
        LoadView::Failed {
            path: &path,
            message: "not a repository"
        }
    );
    assert!(matches!(
        load.retry(false),
        FolderSelection::Load { path: retry, .. } if retry == path
    ));
}

#[test]
fn loading_can_be_cancelled_and_its_late_result_is_stale() {
    let mut load = RepositoryLoad::default();
    let FolderSelection::Load { generation, .. } = load.begin_reload(PathBuf::from("repo"), false)
    else {
        panic!("load should start");
    };

    load.cancel();

    assert_eq!(load.view(), LoadView::Idle);
    assert!(!load.is_current_load(generation));
}

#[test]
fn retry_remembers_a_confirmed_replacement() {
    let mut load = RepositoryLoad::default();
    let path = PathBuf::from("repo");
    assert_eq!(
        load.begin_reload(path.clone(), true),
        FolderSelection::Confirm
    );
    let (generation, _) = load.confirm().expect("confirmed load");
    assert!(load.fail(generation, "temporary error"));

    assert!(matches!(
        load.retry(true),
        FolderSelection::Load { path: retry, .. } if retry == path
    ));
}
