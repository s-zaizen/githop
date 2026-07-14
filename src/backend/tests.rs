use std::fs;

use gix::bstr::ByteSlice;
use tempfile::TempDir;

use super::*;
use crate::model::{DiffContent, FileStatus, LineKind, RepoPath};

#[test]
fn unified_rows_use_three_context_lines_and_globally_unique_ids() {
    let old = b"zero\none\ntwo\nthree\nfour\nfive\nsix\nseven\n";
    let new = b"zero\none\ntwo\nTHREE\nfour\nfive\nsix\nseven\n";
    let mut ids = diff::Ids::default();

    let first = diff::build_rows(old, new, &mut ids, 100).expect("diff fits");
    let second = diff::build_rows(b"a\n", b"b\n", &mut ids, 100).expect("diff fits");

    assert_eq!(first.additions, 1);
    assert_eq!(first.deletions, 1);
    assert_eq!(first.rows[0].kind, LineKind::Hunk);
    assert_eq!(first.rows[0].text, "@@ -1,7 +1,7 @@");
    assert!(first.rows.iter().any(|row| {
        row.kind == LineKind::Deleted && row.old_line == Some(4) && row.text == "three"
    }));
    assert!(first.rows.iter().any(|row| {
        row.kind == LineKind::Added && row.new_line == Some(4) && row.text == "THREE"
    }));
    assert!(second.rows.first().expect("a hunk").id.0 > first.rows.last().expect("a row").id.0);
    assert!(
        second.rows.first().expect("a hunk").hunk_id.0
            > first.rows.first().expect("a hunk").hunk_id.0
    );
}

#[test]
fn unified_rows_enforce_the_limit_without_consuming_ids() {
    let mut ids = diff::Ids::default();
    assert!(matches!(
        diff::build_rows(b"old\n", b"new\n", &mut ids, 2),
        Err(diff::RowLimitExceeded)
    ));

    let rendered = diff::build_rows(b"old\n", b"new\n", &mut ids, 3).expect("fits");
    assert_eq!(rendered.rows[0].id.0, 0);
    assert_eq!(rendered.rows[0].hunk_id.0, 0);
}

#[test]
fn unified_rows_reject_pathological_input_before_interning_it() {
    let mut ids = diff::Ids::default();
    let input = vec![b'\n'; 200_001];

    assert_eq!(
        diff::build_rows(&input, b"", &mut ids, usize::MAX).err(),
        Some(diff::RowLimitExceeded)
    );
    let rendered = diff::build_rows(b"old\n", b"new\n", &mut ids, 3).expect("IDs remain");
    assert_eq!(rendered.rows[0].id.0, 0);
}

#[test]
fn unified_rows_preserve_an_eof_newline_only_change() {
    let mut ids = diff::Ids::default();

    let rendered = diff::build_rows(b"same\n", b"same", &mut ids, 10).expect("diff fits");

    assert_eq!((rendered.additions, rendered.deletions), (1, 1));
    assert_eq!(rendered.rows.len(), 3);
    assert_eq!(rendered.rows[1].text, "same");
    assert_eq!(rendered.rows[2].text, "same");
    assert!(!rendered.rows[1].missing_newline);
    assert!(rendered.rows[2].missing_newline);
    assert!(
        rendered.rows[2]
            .display_text()
            .contains("no newline at EOF")
    );
}

#[test]
fn language_detection_uses_the_final_extension_without_requiring_utf8() {
    assert_eq!(diff::language_for_path(b"src/lib.rs"), "rs");
    assert_eq!(diff::language_for_path(b"web/component.tsx"), "tsx");
    assert_eq!(diff::language_for_path(b"bad\xFF/name.unknown"), "text");
}

#[test]
fn comparison_branch_labels_escape_bidi_and_control_characters() {
    let label = comparison::short_ref_label("refs/heads/review\u{202e}/topic\n".as_bytes());

    assert_eq!(label, "review\\u{202E}/topic\\x0A");
}

#[test]
fn an_unborn_repository_surfaces_untracked_text_and_binary_files() {
    let temp = initialized_repo();
    fs::write(temp.path().join("note.txt"), b"first\nsecond\n").expect("write text");
    fs::write(temp.path().join("asset.bin"), b"a\0b").expect("write binary");

    let loaded = load_blocking(temp.path().to_owned()).expect("load repository");

    assert_eq!(
        loaded.root,
        fs::canonicalize(temp.path()).expect("canonical")
    );
    assert_eq!(loaded.snapshot.files.len(), 2);
    assert_eq!(loaded.snapshot.files[0].display_path(), "asset.bin");
    assert_eq!(loaded.snapshot.files[0].status, FileStatus::Added);
    assert!(matches!(
        loaded.snapshot.files[0].content,
        DiffContent::Binary {
            old_bytes: None,
            new_bytes: Some(3),
            ..
        }
    ));
    let text = &loaded.snapshot.files[1];
    assert_eq!(text.display_path(), "note.txt");
    assert_eq!(text.additions, 2);
    assert_eq!(text.deletions, 0);
    assert!(text.rows.iter().all(|row| row.id.0 < text.rows.len()));
}

#[test]
fn a_clean_repository_has_an_empty_snapshot() {
    let temp = committed_repo(&[("clean.txt", b"unchanged\n")]);

    let loaded = load_blocking(temp.path().to_owned()).expect("load clean repository");

    assert!(loaded.snapshot.files.is_empty());
}

#[test]
fn selected_branch_points_compare_a_commit_to_the_tip_directly() {
    let (temp, base_commit, feature_commit) = feature_repo();
    let selection = ComparisonSelection::new(
        local_branch("feature"),
        commit_point(base_commit),
        ComparisonPoint::BranchTip,
    );

    let loaded = load_blocking_with_selection(temp.path().to_owned(), selection.clone())
        .expect("compare a commit with the selected branch tip");

    assert_eq!(loaded.snapshot.files.len(), 1);
    let file = &loaded.snapshot.files[0];
    assert_eq!(file.display_path(), "tracked.txt");
    assert_eq!(file.status, FileStatus::Modified);
    assert!(
        file.rows
            .iter()
            .any(|row| row.kind == LineKind::Added && row.text == "feature")
    );
    assert_eq!(
        loaded.snapshot.base,
        format!("feature · {}", short_oid(base_commit))
    );
    assert_eq!(
        loaded.snapshot.head,
        format!("feature · Tip @ {}", short_oid(feature_commit))
    );
}

#[test]
fn default_selection_compares_first_parent_to_tip_without_worktree_ui() {
    let (temp, base_commit, tip_commit) = feature_repo();

    let loaded =
        load_blocking_with_selection(temp.path().to_owned(), ComparisonSelection::default())
            .expect("load the branch-history default");

    assert_eq!(
        loaded.comparison.selection().a(),
        Some(&commit_point(base_commit))
    );
    assert_eq!(
        loaded.comparison.selection().b(),
        Some(&ComparisonPoint::BranchTip)
    );
    assert!(
        loaded
            .comparison
            .a_options()
            .iter()
            .chain(loaded.comparison.b_options())
            .all(|option| option.point() != &ComparisonPoint::WorkingTree)
    );
    assert_eq!(
        loaded
            .comparison
            .selected_b()
            .expect("selected tip")
            .to_string(),
        format!("Tip · {}", short_oid(tip_commit))
    );
    assert_eq!(loaded.snapshot.files.len(), 1);
}

#[test]
fn checked_out_branch_tip_to_worktree_composes_local_edits() {
    let (temp, _, _) = feature_repo();
    fs::write(temp.path().join("tracked.txt"), b"feature\nlocal\n").expect("write local edit");
    let selection = ComparisonSelection::new(
        local_branch("feature"),
        ComparisonPoint::BranchTip,
        ComparisonPoint::WorkingTree,
    );

    let loaded = load_blocking_with_selection(temp.path().to_owned(), selection)
        .expect("load composed comparison");
    let file = loaded.snapshot.files.first().expect("changed file");

    assert_eq!(file.additions, 1);
    assert_eq!(file.deletions, 0);
    assert!(
        file.rows
            .iter()
            .any(|row| row.kind == LineKind::Added && row.text == "local")
    );
}

#[test]
fn direct_commit_points_hide_intermediate_commit_states() {
    let (temp, a, d) = linear_history_repo();
    let selection =
        ComparisonSelection::new(local_branch("history"), commit_point(a), commit_point(d));

    let loaded = load_blocking_with_selection(temp.path().to_owned(), selection.clone())
        .expect("compare cumulative commit result");

    assert_eq!(loaded.snapshot.files.len(), 1);
    let file = &loaded.snapshot.files[0];
    assert_eq!(file.display_path(), "story.txt");
    assert!(
        file.rows
            .iter()
            .any(|row| row.kind == LineKind::Deleted && row.text == "A")
    );
    assert!(
        file.rows
            .iter()
            .any(|row| row.kind == LineKind::Added && row.text == "D")
    );
    assert!(
        loaded
            .snapshot
            .files
            .iter()
            .all(|file| file.display_path() != "transient.txt")
    );
    assert_eq!(
        loaded
            .comparison
            .selected_a()
            .map(ComparisonPointOption::point),
        selection.a()
    );
    assert_eq!(
        loaded
            .comparison
            .selected_b()
            .map(ComparisonPointOption::point),
        selection.b()
    );
    assert!(loaded.comparison.a_options().iter().any(|option| {
        matches!(option.point(), ComparisonPoint::Commit(_)) && option.detail().contains("commit B")
    }));
    assert!(
        loaded
            .comparison
            .a_options()
            .iter()
            .all(|option| unicode_width::UnicodeWidthStr::width(option.to_string().as_str()) <= 18)
    );
}

#[test]
fn commit_to_commit_comparison_does_not_mix_index_or_worktree_state() {
    let (temp, a, d) = linear_history_repo();
    fs::write(temp.path().join(".git/index"), b"not an index").expect("corrupt unused index");
    fs::write(temp.path().join("story.txt"), b"unrelated worktree state\n")
        .expect("modify unused worktree");
    let selection =
        ComparisonSelection::new(local_branch("history"), commit_point(a), commit_point(d));

    let loaded = load_blocking_with_selection(temp.path().to_owned(), selection)
        .expect("tree comparison ignores index and worktree");

    assert_eq!(loaded.snapshot.files.len(), 1);
    assert!(
        loaded.snapshot.files[0]
            .rows
            .iter()
            .any(|row| row.kind == LineKind::Added && row.text == "D")
    );
    assert!(
        loaded.snapshot.files[0]
            .rows
            .iter()
            .all(|row| row.text != "unrelated worktree state")
    );
}

#[test]
fn commit_to_commit_comparison_preserves_nested_paths() {
    let temp = committed_repo(&[("src/a.txt", b"before\n")]);
    let repo = gix::open(temp.path()).expect("open nested fixture");
    let a = repo.head_id().expect("commit A").detach();
    let a_tree = repo.head_tree_id_or_empty().expect("tree A").detach();
    let b_tree = edited_tree(
        &repo,
        a_tree,
        &[("src/a.txt", b"after\n"), ("src/nested/b.txt", b"added\n")],
    );
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "2 +0000",
    };
    let b = repo
        .commit_as(
            signature,
            signature,
            "refs/heads/nested",
            "nested paths",
            b_tree,
            [a],
        )
        .expect("commit nested tree")
        .detach();
    drop(repo);

    let loaded = load_blocking_with_selection(
        temp.path().to_owned(),
        ComparisonSelection::new(local_branch("nested"), commit_point(a), commit_point(b)),
    )
    .expect("compare nested trees");

    assert_eq!(
        loaded
            .snapshot
            .files
            .iter()
            .map(|file| file.display_path())
            .collect::<Vec<_>>(),
        ["src/a.txt", "src/nested/b.txt"]
    );
}

#[test]
fn a_second_merge_parent_cannot_be_selected_for_first_parent_review() {
    let (temp, _, second_parent, _) = merge_repo();
    let selection = ComparisonSelection::new(
        local_branch("review"),
        commit_point(second_parent),
        ComparisonPoint::BranchTip,
    );

    let error = load_blocking_with_selection(temp.path().to_owned(), selection)
        .expect_err("second parent is outside the selected branch chain");

    assert!(matches!(
        error,
        RepositoryLoadError::Git {
            stage: GitStage::Revision,
            ref message,
        } if message.contains("first-parent history")
    ));
}

#[test]
fn a_non_checked_out_branch_cannot_select_the_working_tree() {
    let (temp, _, _) = feature_repo();
    let selection = ComparisonSelection::new(
        local_branch("main"),
        ComparisonPoint::BranchTip,
        ComparisonPoint::WorkingTree,
    );

    let error = load_blocking_with_selection(temp.path().to_owned(), selection)
        .expect_err("another branch cannot claim the checked-out worktree");

    assert!(matches!(
        error,
        RepositoryLoadError::Git {
            stage: GitStage::Revision,
            ref message,
        } if message.contains("only for the checked-out branch")
    ));
}

#[test]
fn detached_head_is_a_local_comparison_context_with_worktree_access() {
    let temp = committed_repo(&[("tracked.txt", b"before\n")]);
    let repo = gix::open(temp.path()).expect("open repository");
    let head = repo.head_id().expect("HEAD commit").detach();
    drop(repo);
    fs::write(temp.path().join(".git/HEAD"), format!("{head}\n")).expect("detach HEAD");
    fs::write(temp.path().join("tracked.txt"), b"after\n").expect("edit worktree");

    let loaded = load_blocking(temp.path().to_owned()).expect("load detached comparison");

    assert!(matches!(
        loaded.comparison.selection().branch(),
        ComparisonBranch::DetachedHead(id) if id == &head.to_string()
    ));
    assert!(loaded.comparison.selected_b().is_none());
    assert!(
        loaded
            .comparison
            .b_options()
            .iter()
            .all(|option| option.point() != &ComparisonPoint::WorkingTree)
    );
    assert_eq!(loaded.snapshot.files.len(), 1);

    let branch_loaded = load_blocking_with_selection(
        temp.path().to_owned(),
        ComparisonSelection::for_branch(local_branch("main")),
    )
    .expect("select local branch while HEAD remains detached");
    assert!(branch_loaded.comparison.branch_options().iter().any(|option| {
        matches!(option.branch(), ComparisonBranch::DetachedHead(id) if id == &head.to_string())
    }));
}

#[test]
fn commit_summary_labels_escape_bidi_formatting_controls() {
    let temp = committed_repo(&[("tracked.txt", b"same\n")]);
    let repo = gix::open(temp.path()).expect("open repository");
    let parent = repo.head_id().expect("HEAD commit").detach();
    let tree = repo.head_tree_id_or_empty().expect("HEAD tree").detach();
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "2 +0000",
    };
    let bidi_commit = repo
        .commit_as(
            signature,
            signature,
            "HEAD",
            "spoof \u{202e}txt",
            tree,
            [parent],
        )
        .expect("commit spoofing summary")
        .detach();
    let long_summary = format!("{} SHOULD_NOT_APPEAR", "a".repeat(71));
    repo.commit_as(
        signature,
        signature,
        "HEAD",
        &long_summary,
        tree,
        [bidi_commit],
    )
    .expect("commit long summary");
    drop(repo);

    let loaded = load_blocking(temp.path().to_owned()).expect("load summary labels");
    let labels = loaded
        .comparison
        .a_options()
        .iter()
        .map(ComparisonPointOption::detail)
        .collect::<Vec<_>>();

    assert!(labels.iter().any(|label| label.contains("\\u{202E}")));
    assert!(labels.iter().all(|label| !label.contains('\u{202e}')));
    assert!(
        labels
            .iter()
            .all(|label| !label.contains("SHOULD_NOT_APPEAR"))
    );
}

#[test]
fn comparison_catalog_is_bounded_local_and_keeps_the_selection() {
    let (temp, first_parent, _, _) = merge_repo();
    let refs = temp.path().join(".git/refs/heads");
    for index in 0..80 {
        fs::write(
            refs.join(format!("candidate-{index:03}")),
            format!("{first_parent}\n"),
        )
        .expect("write candidate ref");
    }
    let selected_ref = b"refs/heads/selected-outside-cap";
    fs::write(
        refs.join("selected-outside-cap"),
        format!("{first_parent}\n"),
    )
    .expect("write selected ref");
    let requested = ComparisonSelection::for_branch(ComparisonBranch::LocalBranch(
        RepoPath::from_git_bytes(selected_ref),
    ));

    let loaded = load_blocking_with_selection(temp.path().to_owned(), requested)
        .expect("load selected target");
    let target_options = loaded.comparison.branch_options().len();

    assert_eq!(
        loaded
            .comparison
            .selected_branch()
            .map(ComparisonBranchOption::branch),
        Some(&ComparisonBranch::LocalBranch(RepoPath::from_git_bytes(
            selected_ref
        )))
    );
    // Sixty-four discovered refs plus selected and checked-out contexts outside that cap.
    assert!(target_options <= 66);
    assert!(
        !loaded
            .comparison
            .b_options()
            .iter()
            .any(|option| { option.point() == &ComparisonPoint::WorkingTree })
    );
    assert!(
        loaded
            .comparison
            .selected_branch()
            .expect("selected option")
            .detail()
            .starts_with("selected-outside-cap")
    );
    assert!(
        unicode_width::UnicodeWidthStr::width(
            loaded
                .comparison
                .selected_branch()
                .expect("selected option")
                .to_string()
                .as_str(),
        ) <= 15
    );
    assert!(loaded.snapshot.snapshot_id.starts_with("diff:"));
}

#[test]
fn catalog_omits_remote_refs_and_merge_parent_pseudo_options() {
    let (temp, first_parent, second_parent, _) = merge_repo();
    let remote_refs = temp.path().join(".git/refs/remotes/origin");
    fs::create_dir_all(&remote_refs).expect("create remote refs");
    fs::write(remote_refs.join("remote-only"), format!("{first_parent}\n"))
        .expect("write remote-only ref");

    let loaded = load_blocking(temp.path().to_owned()).expect("load merge comparison");
    let branches = loaded.comparison.branch_options();

    assert!(branches.iter().any(|option| {
        matches!(
            option.branch(),
            ComparisonBranch::LocalBranch(path) if path.as_bytes() == b"refs/heads/topic"
        )
    }));
    assert!(!branches.iter().any(|option| {
        matches!(
            option.branch(),
            ComparisonBranch::LocalBranch(path)
                if path.as_bytes().starts_with(b"refs/remotes/")
        )
    }));
    let mut points = loaded
        .comparison
        .a_options()
        .iter()
        .chain(loaded.comparison.b_options());
    assert!(
        !points.clone().any(|option| {
            option.point() == &ComparisonPoint::Commit(second_parent.to_string())
        })
    );
    assert!(!points.any(|option| option.detail().contains("parent")));
}

#[test]
fn missing_local_branch_fails_without_falling_back() {
    let (temp, _, _, _) = merge_repo();
    let selection = ComparisonSelection::for_branch(ComparisonBranch::LocalBranch(RepoPath::from(
        "refs/heads/missing",
    )));

    let error = load_blocking_with_selection(temp.path().to_owned(), selection)
        .expect_err("missing target must fail");

    assert!(matches!(
        error,
        RepositoryLoadError::Git {
            stage: GitStage::Revision,
            ref message,
        } if message.contains("selected local branch no longer exists")
    ));
}

#[test]
fn oversized_selected_commit_metadata_is_rejected_before_resolution() {
    let temp = committed_repo(&[("tracked.txt", b"same\n")]);
    let repo = gix::open(temp.path()).expect("open repository");
    let parent = repo.head_id().expect("HEAD").detach();
    let tree = repo.head_tree_id_or_empty().expect("HEAD tree").detach();
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "2 +0000",
    };
    let message = "x".repeat(1024 * 1024 + 128);
    repo.commit_as(
        signature,
        signature,
        "refs/heads/huge",
        &message,
        tree,
        [parent],
    )
    .expect("write oversized commit");
    drop(repo);
    let selection = ComparisonSelection::for_branch(local_branch("huge"));

    let error = load_blocking_with_selection(temp.path().to_owned(), selection)
        .expect_err("oversized commit metadata must fail");

    assert!(matches!(
        error,
        RepositoryLoadError::Git {
            stage: GitStage::Revision,
            ref message,
        } if message.contains("exceeds the 1048576-byte metadata limit")
    ));
}

#[test]
fn explicit_remote_tracking_target_is_rejected() {
    let (temp, _, _, _) = merge_repo();
    let selection = ComparisonSelection::for_branch(ComparisonBranch::LocalBranch(RepoPath::from(
        "refs/remotes/origin/main",
    )));

    let error = load_blocking_with_selection(temp.path().to_owned(), selection)
        .expect_err("remote tracking refs are not selectable");

    assert!(matches!(
        error,
        RepositoryLoadError::Git {
            stage: GitStage::Revision,
            ref message,
        } if message.contains("not a bounded local branch reference")
    ));
}

#[test]
fn a_commit_whose_tree_id_is_not_a_tree_is_rejected_before_loading() {
    let temp = committed_repo(&[("tracked.txt", b"same\n")]);
    let repo = gix::open(temp.path()).expect("open repository");
    let parent = repo.head_id().expect("HEAD commit").detach();
    let not_a_tree = repo.write_blob(b"not a tree").expect("write blob").detach();
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "2 +0000",
    };
    repo.commit_as(
        signature,
        signature,
        "refs/heads/malformed-tree",
        "malformed tree fixture",
        not_a_tree,
        [parent],
    )
    .expect("write commit with a non-tree object ID");
    drop(repo);

    let error = load_blocking_with_selection(
        temp.path().to_owned(),
        ComparisonSelection::for_branch(local_branch("malformed-tree")),
    )
    .expect_err("non-tree root object must fail before loading as a tree");

    assert!(matches!(
        error,
        RepositoryLoadError::Git {
            stage: GitStage::Object,
            ref message,
        } if message.contains("does not identify a tree")
    ));
}

#[test]
fn worktree_comparison_preflights_descendant_tree_objects() {
    let temp = committed_repo(&[("tracked.txt", b"same\n")]);
    let repo = gix::open(temp.path()).expect("open repository");
    let parent = repo.head_id().expect("HEAD commit").detach();
    let not_a_tree = repo
        .write_blob(b"not a nested tree")
        .expect("write blob")
        .detach();
    let empty = repo.empty_tree();
    let mut editor = empty.edit().expect("edit root tree");
    editor
        .upsert("nested", gix::object::tree::EntryKind::Tree, not_a_tree)
        .expect("insert malformed nested tree entry");
    let root_tree = editor.write().expect("write root tree").detach();
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "2 +0000",
    };
    repo.commit_as(
        signature,
        signature,
        "refs/heads/malformed-nested-tree",
        "malformed nested tree fixture",
        root_tree,
        [parent],
    )
    .expect("write malformed nested tree commit");
    drop(editor);
    drop(empty);
    drop(repo);
    fs::write(
        temp.path().join(".git/HEAD"),
        b"ref: refs/heads/malformed-nested-tree\n",
    )
    .expect("switch fixture HEAD");

    let error = load_blocking(temp.path().to_owned())
        .expect_err("descendant tree must be bounded before status traversal");

    assert!(matches!(
        error,
        RepositoryLoadError::Git {
            stage: GitStage::Object,
            ref message,
        } if message.contains("non-tree object")
    ));
}

#[test]
fn a_bare_repository_is_rejected_explicitly() {
    let temp = TempDir::new().expect("tempdir");
    gix::init_bare(temp.path()).expect("initialize bare repository");

    let error = load_blocking(temp.path().to_owned()).expect_err("bare repository");

    assert!(matches!(error, RepositoryLoadError::BareRepository { .. }));
}

#[test]
fn head_to_worktree_composes_modified_deleted_and_untracked_paths() {
    let temp = committed_repo(&[
        ("delete.txt", b"delete me\n"),
        ("modify.txt", b"before\nkeep\n"),
        ("rename.txt", b"same bytes\n"),
    ]);
    fs::remove_file(temp.path().join("delete.txt")).expect("delete tracked file");
    fs::write(temp.path().join("modify.txt"), b"after\nkeep\n").expect("modify file");
    fs::rename(
        temp.path().join("rename.txt"),
        temp.path().join("renamed.txt"),
    )
    .expect("rename file");
    fs::write(temp.path().join("untracked.txt"), b"new\n").expect("add file");

    let loaded = load_blocking(temp.path().to_owned()).expect("load repository");
    let files = &loaded.snapshot.files;

    assert_eq!(files.len(), 5);
    assert_eq!(files[0].display_path(), "delete.txt");
    assert_eq!(files[0].status, FileStatus::Deleted);
    assert_eq!(files[1].display_path(), "modify.txt");
    assert_eq!(files[1].status, FileStatus::Modified);
    assert_eq!(files[2].display_path(), "rename.txt");
    assert_eq!(files[2].status, FileStatus::Deleted);
    assert_eq!(files[3].display_path(), "renamed.txt");
    assert_eq!(files[3].status, FileStatus::Added);
    assert_eq!(files[4].display_path(), "untracked.txt");
    assert_eq!(files[4].status, FileStatus::Added);

    let ids: BTreeSet<_> = files
        .iter()
        .flat_map(|file| file.rows.iter().map(|row| row.id))
        .collect();
    assert_eq!(
        ids.len(),
        files.iter().map(|file| file.rows.len()).sum::<usize>()
    );
}

#[test]
fn working_tree_to_branch_tip_reverses_content_and_line_sides() {
    let temp = committed_repo(&[("tracked.txt", b"before\nkeep\n")]);
    fs::write(temp.path().join("tracked.txt"), b"after\nkeep\n").expect("modify worktree");
    let selection = ComparisonSelection::new(
        ComparisonBranch::CheckedOut,
        ComparisonPoint::WorkingTree,
        ComparisonPoint::BranchTip,
    );

    let loaded = load_blocking_with_selection(temp.path().to_owned(), selection)
        .expect("compare worktree to branch tip");
    let file = loaded.snapshot.files.first().expect("reversed change");

    assert_eq!(file.status, FileStatus::Modified);
    assert!(file.rows.iter().any(|row| {
        row.kind == LineKind::Deleted && row.old_line == Some(1) && row.text == "after"
    }));
    assert!(file.rows.iter().any(|row| {
        row.kind == LineKind::Added && row.new_line == Some(1) && row.text == "before"
    }));
}

#[test]
fn identical_fixed_points_produce_an_empty_snapshot() {
    let temp = committed_repo(&[("tracked.txt", b"same\n")]);
    let selection = ComparisonSelection::new(
        ComparisonBranch::CheckedOut,
        ComparisonPoint::BranchTip,
        ComparisonPoint::BranchTip,
    );

    let loaded = load_blocking_with_selection(temp.path().to_owned(), selection)
        .expect("identical fixed points are a valid empty comparison");

    assert!(loaded.snapshot.files.is_empty());
    assert_eq!(
        loaded.comparison.selection().a(),
        Some(&ComparisonPoint::BranchTip)
    );
    assert_eq!(
        loaded.comparison.selection().b(),
        Some(&ComparisonPoint::BranchTip)
    );
}

#[test]
fn staged_changes_are_compared_to_the_final_worktree() {
    let temp = committed_repo(&[("tracked.txt", b"head\n")]);
    let repo = gix::open(temp.path()).expect("open repository");
    let staged = repo
        .write_blob(b"staged\n")
        .expect("write staged blob")
        .detach();
    let mut index = repo.open_index().expect("open index");
    index
        .entry_mut_by_path_and_stage(
            b"tracked.txt".as_bstr(),
            gix::index::entry::Stage::Unconflicted,
        )
        .expect("tracked entry")
        .id = staged;
    index
        .write(gix::index::write::Options::default())
        .expect("write staged index");
    fs::write(temp.path().join("tracked.txt"), b"staged\n").expect("write worktree");
    drop(index);
    drop(repo);

    let loaded = load_blocking(temp.path().to_owned()).expect("load repository");

    assert_eq!(loaded.snapshot.files.len(), 1);
    assert_eq!(loaded.snapshot.files[0].status, FileStatus::Modified);
    assert!(
        loaded.snapshot.files[0]
            .rows
            .iter()
            .any(|row| row.kind == LineKind::Added && row.text == "staged")
    );
}

#[test]
fn fresh_index_fingerprint_detects_a_same_path_change_with_restored_mtime() {
    let temp = committed_repo(&[("tracked.txt", b"head\n")]);
    let repo = gix::open(temp.path()).expect("open repository");
    let index_path = repo.index_path();
    let original_modified = fs::metadata(&index_path)
        .expect("index metadata")
        .modified()
        .expect("index mtime");
    let before = index_fingerprint(&open_index_fresh(&repo).expect("initial index"));

    let replacement = repo
        .write_blob(b"staged\n")
        .expect("write replacement blob")
        .detach();
    let mut index = repo.open_index().expect("open mutable index");
    index
        .entry_mut_by_path_and_stage(
            b"tracked.txt".as_bstr(),
            gix::index::entry::Stage::Unconflicted,
        )
        .expect("tracked entry")
        .id = replacement;
    index
        .write(gix::index::write::Options::default())
        .expect("write changed index");
    drop(index);
    fs::OpenOptions::new()
        .write(true)
        .open(index_path)
        .expect("open index timestamps")
        .set_times(fs::FileTimes::new().set_modified(original_modified))
        .expect("restore index mtime");

    let after = index_fingerprint(&open_index_fresh(&repo).expect("fresh changed index"));

    assert_ne!(before, after);
}

#[test]
fn fresh_repository_recheck_sees_a_packed_ref_change_with_restored_mtime() {
    let temp = committed_repo(&[("tracked.txt", b"head\n")]);
    let git_dir = temp.path().join(".git");
    let head_ref = fs::read_to_string(git_dir.join("HEAD"))
        .expect("read HEAD")
        .strip_prefix("ref: ")
        .expect("symbolic HEAD")
        .trim()
        .to_owned();
    let repo = gix::open(temp.path()).expect("open repository");
    let old_commit = repo.head_id().expect("HEAD commit").detach();
    let old_tree = repo.head_tree_id_or_empty().expect("HEAD tree").detach();
    let base_tree = repo.find_tree(old_tree).expect("base tree");
    let mut editor = base_tree.edit().expect("tree editor");
    let blob = repo
        .write_blob(b"next\n")
        .expect("replacement blob")
        .detach();
    editor
        .upsert("tracked.txt", gix::object::tree::EntryKind::Blob, blob)
        .expect("replace tree entry");
    let new_tree = editor.write().expect("write replacement tree").detach();
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "2 +0000",
    };
    let new_commit = repo
        .commit_as(
            signature,
            signature,
            "refs/heads/next",
            "next fixture",
            new_tree,
            [old_commit],
        )
        .expect("write next commit")
        .detach();
    drop(editor);
    drop(base_tree);
    drop(repo);

    let packed_refs = git_dir.join("packed-refs");
    fs::write(
        &packed_refs,
        format!("# pack-refs with: peeled fully-peeled sorted\n{old_commit} {head_ref}\n"),
    )
    .expect("write initial packed ref");
    fs::remove_file(git_dir.join(&head_ref)).expect("remove loose HEAD ref");
    let cached = open_repository(temp.path()).expect("open cached repository");
    assert_eq!(
        cached
            .head_tree_id_or_empty()
            .expect("cached HEAD tree")
            .detach(),
        old_tree
    );
    let original_modified = fs::metadata(&packed_refs)
        .expect("packed-refs metadata")
        .modified()
        .expect("packed-refs mtime");
    fs::write(
        &packed_refs,
        format!("# pack-refs with: peeled fully-peeled sorted\n{new_commit} {head_ref}\n"),
    )
    .expect("replace packed ref");
    fs::OpenOptions::new()
        .write(true)
        .open(&packed_refs)
        .expect("open packed-ref timestamps")
        .set_times(fs::FileTimes::new().set_modified(original_modified))
        .expect("restore packed-ref mtime");

    let fresh = open_repository(temp.path()).expect("fresh repository");

    assert_eq!(
        fresh
            .head_tree_id_or_empty()
            .expect("fresh HEAD tree")
            .detach(),
        new_tree
    );
}

#[test]
fn distant_changes_form_multiple_review_hunks() {
    let old = (1..=24)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    let temp = committed_repo(&[("multi.txt", old.as_bytes())]);
    let new = old
        .replace("line 2\n", "changed 2\n")
        .replace("line 22\n", "changed 22\n");
    fs::write(temp.path().join("multi.txt"), new).expect("write distant changes");

    let loaded = load_blocking(temp.path().to_owned()).expect("load repository");
    let file = loaded.snapshot.files.first().expect("changed file");
    let hunks = file
        .rows
        .iter()
        .filter(|row| row.kind == LineKind::Hunk)
        .count();

    assert_eq!(hunks, 2);
}

#[test]
fn a_staged_deletion_restored_in_the_worktree_collapses_to_clean() {
    let temp = committed_repo(&[("tracked.txt", b"head\n")]);
    let repo = gix::open(temp.path()).expect("open repository");
    let mut index = repo.open_index().expect("open index");
    let position = index
        .entry_index_by_path(b"tracked.txt".as_bstr())
        .expect("tracked entry position");
    index.remove_entry_at_index(position);
    index
        .write(gix::index::write::Options::default())
        .expect("write staged deletion");
    drop(index);
    drop(repo);

    let loaded = load_blocking(temp.path().to_owned()).expect("load repository");

    assert!(loaded.snapshot.files.is_empty());
}

#[test]
fn snapshot_id_is_stable_for_one_surface_and_changes_with_content() {
    let temp = initialized_repo();
    fs::write(temp.path().join("note.txt"), b"one\n").expect("write file");

    let first = load_blocking(temp.path().to_owned()).expect("first load");
    let second = load_blocking(temp.path().to_owned()).expect("second load");
    assert_eq!(first.snapshot.snapshot_id, second.snapshot.snapshot_id);

    fs::write(temp.path().join("note.txt"), b"two\n").expect("change file");
    let changed = load_blocking(temp.path().to_owned()).expect("changed load");
    assert_ne!(first.snapshot.snapshot_id, changed.snapshot.snapshot_id);
}

#[test]
fn snapshot_id_changes_for_same_size_binary_content() {
    let temp = initialized_repo();
    fs::write(temp.path().join("asset.bin"), b"a\0b").expect("write binary");
    let first = load_blocking(temp.path().to_owned()).expect("first load");

    fs::write(temp.path().join("asset.bin"), b"c\0d").expect("replace binary");
    let changed = load_blocking(temp.path().to_owned()).expect("changed load");

    assert_ne!(first.snapshot.snapshot_id, changed.snapshot.snapshot_id);
}

#[test]
fn non_repository_error_is_cloneable_and_descriptive() {
    let temp = TempDir::new().expect("tempdir");
    let error = load_blocking(temp.path().to_owned()).expect_err("not a repo");
    let cloned = error.clone();

    assert!(matches!(error, RepositoryLoadError::Discovery { .. }));
    assert!(
        cloned
            .to_string()
            .contains("could not discover a Git repository")
    );
}

#[test]
fn a_folder_inside_the_worktree_discovers_the_repository_root() {
    let temp = initialized_repo();
    let nested = temp.path().join("src/nested");
    fs::create_dir_all(&nested).expect("create nested folder");
    fs::write(temp.path().join("note.txt"), b"hello\n").expect("write file");

    let loaded = load_blocking(nested).expect("discover parent repository");

    assert_eq!(loaded.root, fs::canonicalize(temp.path()).expect("root"));
    assert_eq!(loaded.snapshot.files.len(), 1);
}

#[test]
fn async_entry_point_uses_the_blocking_worker() {
    let temp = initialized_repo();
    fs::write(temp.path().join("note.txt"), b"hello\n").expect("write file");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");

    let loaded = runtime
        .block_on(load_repository_with_selection(
            temp.path().to_owned(),
            ComparisonSelection::default(),
            RepositoryLoadCancellation::default(),
        ))
        .expect("load through worker");

    assert!(loaded.snapshot.files.is_empty());
    assert_eq!(
        loaded.comparison.selection().a(),
        Some(&ComparisonPoint::BranchTip)
    );
    assert_eq!(
        loaded.comparison.selection().b(),
        Some(&ComparisonPoint::BranchTip)
    );
}

#[test]
fn a_cancelled_request_stops_before_repository_work() {
    let temp = initialized_repo();
    let cancellation = RepositoryLoadCancellation::default();
    cancellation.cancel();

    let error = load_repository_blocking(
        temp.path().to_owned(),
        &ComparisonSelection::default(),
        &cancellation,
    )
    .expect_err("cancelled load");

    assert_eq!(error, RepositoryLoadError::Cancelled);
}

#[cfg(target_os = "linux")]
#[test]
fn git_paths_remain_byte_exact_when_the_platform_supports_it() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let temp = initialized_repo();
    let filename = OsString::from_vec(b"bad\xFF.rs".to_vec());
    fs::write(temp.path().join(filename), b"fn main() {}\n").expect("write file");

    let loaded = load_blocking(temp.path().to_owned()).expect("load repository");

    assert_eq!(loaded.snapshot.files.len(), 1);
    assert_eq!(
        loaded.snapshot.files[0]
            .new_path
            .as_ref()
            .expect("new path")
            .as_bytes(),
        b"bad\xFF.rs"
    );
}

#[cfg(unix)]
#[test]
fn repository_local_clean_filter_is_never_executed() {
    use std::fs::OpenOptions;
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt;

    let temp = committed_repo(&[("tracked.txt", b"before\n")]);
    let marker = temp.path().join("filter-was-executed");
    let script = temp.path().join("evil-filter.sh");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\ntouch '{}'
cat\n",
            marker.display()
        ),
    )
    .expect("write filter script");
    let mut permissions = fs::metadata(&script)
        .expect("script metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&script, permissions).expect("make script executable");

    let mut config = OpenOptions::new()
        .append(true)
        .open(temp.path().join(".git/config"))
        .expect("open local config");
    writeln!(
        config,
        "\n[filter \"evil\"]\n\tclean = {}\n\tsmudge = {}",
        script.display(),
        script.display()
    )
    .expect("append malicious filter");
    fs::write(temp.path().join(".gitattributes"), "*.txt filter=evil\n").expect("write attributes");
    // Keep the size identical so status must compare content and would reach the
    // clean-filter pipeline if command drivers were not rejected.
    fs::write(temp.path().join("tracked.txt"), b"after!\n").expect("modify tracked file");

    let loaded = load_blocking(temp.path().to_owned()).expect("load repository");

    assert!(!marker.exists(), "repository filter command was executed");
    assert!(
        loaded
            .snapshot
            .files
            .iter()
            .any(|file| file.display_path() == "tracked.txt")
    );
}

#[test]
fn safe_git_normalization_avoids_crlf_only_diff_noise() {
    use std::fs::OpenOptions;
    use std::io::Write as _;

    let temp = committed_repo(&[("tracked.txt", b"one\ntwo\n")]);
    let mut config = OpenOptions::new()
        .append(true)
        .open(temp.path().join(".git/config"))
        .expect("open local config");
    writeln!(config, "\n[core]\n\tautocrlf = true").expect("enable CRLF conversion");
    fs::write(temp.path().join("tracked.txt"), b"one\r\nTWO\r\n")
        .expect("write CRLF worktree content");

    let loaded = load_blocking(temp.path().to_owned()).expect("load repository");
    let file = loaded
        .snapshot
        .files
        .iter()
        .find(|file| file.display_path() == "tracked.txt")
        .expect("tracked diff");

    assert_eq!((file.additions, file.deletions), (1, 1));
    assert!(
        file.rows
            .iter()
            .any(|row| { row.kind == LineKind::Context && row.text == "one" })
    );
    assert!(file.rows.iter().all(|row| !row.text.ends_with('\r')));
}

#[cfg(unix)]
#[test]
fn executable_bit_changes_are_explicit_metadata_diffs() {
    use std::os::unix::fs::PermissionsExt;

    let temp = committed_repo(&[("script.sh", b"#!/bin/sh\n")]);
    let path = temp.path().join("script.sh");
    let mut permissions = fs::metadata(&path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("make executable");

    let loaded = load_blocking(temp.path().to_owned()).expect("load repository");
    let file = loaded.snapshot.files.first().expect("mode change");

    assert_eq!(file.mode_change(), Some((0o100644, 0o100755)));
    assert!(matches!(
        file.content,
        DiffContent::MetadataOnly {
            old_mode: 0o100644,
            new_mode: 0o100755
        }
    ));
}

#[cfg(unix)]
#[test]
fn symbolic_link_target_changes_are_preview_only() {
    use std::os::unix::fs::symlink;

    let temp = committed_symlink("link", b"old-target");
    fs::remove_file(temp.path().join("link")).expect("remove old link");
    symlink("new-target", temp.path().join("link")).expect("create new link");

    let loaded = load_blocking(temp.path().to_owned()).expect("load repository");
    let file = loaded.snapshot.files.first().expect("symlink change");

    assert!(matches!(
        &file.content,
        DiffContent::Symlink {
            old_target: Some(old),
            new_target: Some(new),
        } if old == b"old-target" && new == b"new-target"
    ));
    assert!(file.rows.is_empty());
}

#[cfg(unix)]
#[test]
fn directory_to_symlink_type_change_is_preview_only_instead_of_failing_load() {
    use std::os::unix::fs::symlink;

    let temp = committed_repo(&[("entry/child.txt", b"child\n")]);
    fs::remove_dir_all(temp.path().join("entry")).expect("remove tracked directory");
    symlink("new-target", temp.path().join("entry")).expect("create replacement link");

    let loaded = load_blocking(temp.path().to_owned()).expect("load type change");
    let file = loaded
        .snapshot
        .files
        .iter()
        .find(|file| file.display_path() == "entry")
        .expect("replacement entry");

    assert!(matches!(
        &file.content,
        DiffContent::Unsupported { reason } if reason.contains("symbolic link")
    ));
}

#[cfg(unix)]
#[test]
fn regular_to_symlink_type_change_does_not_label_file_bytes_as_a_link_target() {
    use std::os::unix::fs::symlink;

    let temp = committed_repo(&[("entry", b"regular file bytes\n")]);
    fs::remove_file(temp.path().join("entry")).expect("remove tracked file");
    symlink("new-target", temp.path().join("entry")).expect("create replacement link");

    let loaded = load_blocking(temp.path().to_owned()).expect("load type change");
    let file = loaded.snapshot.files.first().expect("replacement entry");

    assert!(matches!(
        &file.content,
        DiffContent::Unsupported { reason } if reason.contains("symbolic link")
    ));
}

#[cfg(unix)]
#[test]
fn loader_never_reads_a_tracked_path_through_an_external_parent_symlink() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::fs::symlink;

    let temp = committed_repo(&[("escape/secret.txt", b"inside\n")]);
    fs::remove_dir_all(temp.path().join("escape")).expect("remove tracked directory");
    let outside = TempDir::new().expect("outside tempdir");
    let secret = outside.path().join("secret.txt");
    fs::write(&secret, b"outside must not be read\n").expect("write outside file");
    let mut permissions = fs::metadata(&secret)
        .expect("secret metadata")
        .permissions();
    permissions.set_mode(0o000);
    fs::set_permissions(&secret, permissions).expect("make outside file unreadable");
    symlink(outside.path(), temp.path().join("escape")).expect("replace parent with symlink");

    let loaded = load_blocking(temp.path().to_owned()).expect("safe preview-only load");
    let child = loaded
        .snapshot
        .files
        .iter()
        .find(|file| file.display_path() == "escape/secret.txt")
        .expect("protected child");

    assert!(matches!(
        &child.content,
        DiffContent::Unsupported { reason } if reason.contains("nested content was not inspected")
    ));
    assert!(child.rows.is_empty());
}

#[cfg(unix)]
#[test]
fn loader_does_not_follow_a_tracked_parent_symlink_even_when_it_points_inside_root() {
    use std::os::unix::fs::symlink;

    let temp = committed_repo(&[
        ("entry/secret.txt", b"original\n"),
        ("target/secret.txt", b"different target\n"),
    ]);
    fs::remove_dir_all(temp.path().join("entry")).expect("remove tracked directory");
    symlink("target", temp.path().join("entry")).expect("replace parent with internal symlink");

    let loaded = load_blocking(temp.path().to_owned()).expect("safe preview-only load");
    let child = loaded
        .snapshot
        .files
        .iter()
        .find(|file| file.display_path() == "entry/secret.txt")
        .expect("protected child");

    assert!(matches!(
        &child.content,
        DiffContent::Unsupported { reason } if reason.contains("nested content was not inspected")
    ));
    assert!(child.rows.is_empty());
}

#[cfg(unix)]
#[test]
fn head_child_stays_blocked_after_its_index_entry_was_deleted() {
    use std::os::unix::fs::symlink;

    let temp = committed_repo(&[
        ("entry/secret.txt", b"head child\n"),
        ("target/secret.txt", b"unrelated target\n"),
    ]);
    let repo = gix::open(temp.path()).expect("open repository");
    let mut index = repo.open_index().expect("open index");
    let position = index
        .entry_index_by_path(b"entry/secret.txt".as_bstr())
        .expect("tracked child");
    index.remove_entry_at_index(position);
    index
        .write(gix::index::write::Options::default())
        .expect("write staged deletion");
    drop(index);
    drop(repo);
    fs::remove_dir_all(temp.path().join("entry")).expect("remove tracked directory");
    symlink("target", temp.path().join("entry")).expect("replace parent with internal symlink");

    let loaded = load_blocking(temp.path().to_owned()).expect("safe preview-only load");
    let child = loaded
        .snapshot
        .files
        .iter()
        .find(|file| file.display_path() == "entry/secret.txt")
        .expect("HEAD child");

    assert!(matches!(
        &child.content,
        DiffContent::Unsupported { reason } if reason.contains("nested content was not inspected")
    ));
    assert!(child.rows.is_empty());
}

#[cfg(unix)]
#[test]
fn loader_handles_a_parent_symlink_that_points_to_a_regular_file() {
    use std::os::unix::fs::symlink;

    let temp = committed_repo(&[
        ("entry/child.txt", b"original\n"),
        ("target.txt", b"regular target\n"),
    ]);
    fs::remove_dir_all(temp.path().join("entry")).expect("remove tracked directory");
    symlink("target.txt", temp.path().join("entry"))
        .expect("replace parent with file-pointing symlink");

    let loaded = load_blocking(temp.path().to_owned()).expect("safe preview-only load");
    let child = loaded
        .snapshot
        .files
        .iter()
        .find(|file| file.display_path() == "entry/child.txt")
        .expect("protected child");

    assert!(matches!(
        &child.content,
        DiffContent::Unsupported { reason } if reason.contains("nested content was not inspected")
    ));
}

#[test]
fn loader_handles_a_tracked_directory_replaced_by_a_regular_file() {
    let temp = committed_repo(&[("entry/child.txt", b"original\n")]);
    fs::remove_dir_all(temp.path().join("entry")).expect("remove tracked directory");
    fs::write(temp.path().join("entry"), b"replacement file\n")
        .expect("replace directory with file");

    let loaded = load_blocking(temp.path().to_owned()).expect("safe preview-only load");
    let child = loaded
        .snapshot
        .files
        .iter()
        .find(|file| file.display_path() == "entry/child.txt")
        .expect("protected child");

    assert!(matches!(
        &child.content,
        DiffContent::Unsupported { reason } if reason.contains("nested content was not inspected")
    ));
}

fn initialized_repo() -> TempDir {
    let temp = TempDir::new().expect("tempdir");
    gix::init(temp.path()).expect("initialize repository");
    temp
}

fn load_blocking(path: PathBuf) -> Result<LoadedRepository, RepositoryLoadError> {
    load_blocking_with_selection(
        path,
        ComparisonSelection::new(
            ComparisonBranch::CheckedOut,
            ComparisonPoint::BranchTip,
            ComparisonPoint::WorkingTree,
        ),
    )
}

fn load_blocking_with_selection(
    path: PathBuf,
    selection: ComparisonSelection,
) -> Result<LoadedRepository, RepositoryLoadError> {
    load_repository_blocking(path, &selection, &RepositoryLoadCancellation::default())
}

fn local_branch(name: &str) -> ComparisonBranch {
    ComparisonBranch::LocalBranch(RepoPath::from(format!("refs/heads/{name}")))
}

fn commit_point(id: gix::ObjectId) -> ComparisonPoint {
    ComparisonPoint::Commit(id.to_string())
}

fn short_oid(id: gix::ObjectId) -> String {
    id.to_string().chars().take(8).collect()
}

fn committed_repo(entries: &[(&str, &[u8])]) -> TempDir {
    let temp = initialized_repo();
    let repo = gix::open(temp.path()).expect("open repository");
    let empty = repo.empty_tree();
    let mut editor = empty.edit().expect("tree editor");
    for (path, contents) in entries {
        let blob_id = repo.write_blob(contents).expect("write blob").detach();
        editor
            .upsert(*path, gix::object::tree::EntryKind::Blob, blob_id)
            .expect("insert tree entry");
        if let Some(parent) = temp.path().join(path).parent() {
            fs::create_dir_all(parent).expect("create worktree parent");
        }
        fs::write(temp.path().join(path), contents).expect("write worktree file");
    }
    let tree_id = editor.write().expect("write tree").detach();
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "1 +0000",
    };
    repo.commit_as(
        signature,
        signature,
        "HEAD",
        "initial fixture",
        tree_id,
        std::iter::empty::<gix::ObjectId>(),
    )
    .expect("commit tree");
    let mut index = repo.index_from_tree(&tree_id).expect("create index");
    index
        .write(gix::index::write::Options::default())
        .expect("write index");
    drop(editor);
    drop(empty);
    drop(repo);
    temp
}

fn feature_repo() -> (TempDir, gix::ObjectId, gix::ObjectId) {
    let temp = committed_repo(&[("tracked.txt", b"base\n")]);
    let repo = gix::open(temp.path()).expect("open base repository");
    let base_commit = repo.head_id().expect("base commit").detach();
    let base_tree_id = repo.head_tree_id_or_empty().expect("base tree").detach();
    let base_tree = repo.find_tree(base_tree_id).expect("load base tree");
    let mut editor = base_tree.edit().expect("edit feature tree");
    let feature_blob = repo
        .write_blob(b"feature\n")
        .expect("write feature blob")
        .detach();
    editor
        .upsert(
            "tracked.txt",
            gix::object::tree::EntryKind::Blob,
            feature_blob,
        )
        .expect("update feature path");
    let feature_tree = editor.write().expect("write feature tree").detach();
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "2 +0000",
    };
    let feature_commit = repo
        .commit_as(
            signature,
            signature,
            "refs/heads/feature",
            "feature fixture",
            feature_tree,
            [base_commit],
        )
        .expect("commit feature tree")
        .detach();
    let mut index = repo
        .index_from_tree(&feature_tree)
        .expect("create feature index");
    index
        .write(gix::index::write::Options::default())
        .expect("write feature index");
    fs::write(temp.path().join("tracked.txt"), b"feature\n").expect("write feature worktree");

    let git_dir = temp.path().join(".git");
    fs::write(git_dir.join("HEAD"), b"ref: refs/heads/feature\n").expect("switch fixture HEAD");

    drop(index);
    drop(editor);
    drop(base_tree);
    drop(repo);
    (temp, base_commit, feature_commit)
}

fn linear_history_repo() -> (TempDir, gix::ObjectId, gix::ObjectId) {
    let temp = committed_repo(&[("story.txt", b"A\n")]);
    let repo = gix::open(temp.path()).expect("open history fixture");
    let a = repo.head_id().expect("commit A").detach();
    let a_tree = repo.head_tree_id_or_empty().expect("tree A").detach();
    let b_tree = edited_tree(&repo, a_tree, &[("story.txt", b"B\n")]);
    let c_tree = edited_tree(
        &repo,
        b_tree,
        &[("story.txt", b"C\n"), ("transient.txt", b"temporary\n")],
    );
    let d_tree = edited_tree(&repo, a_tree, &[("story.txt", b"D\n")]);
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "2 +0000",
    };
    let b = repo
        .commit_as(
            signature,
            signature,
            "refs/heads/history",
            "commit B",
            b_tree,
            [a],
        )
        .expect("commit B")
        .detach();
    let c = repo
        .commit_as(
            signature,
            signature,
            "refs/heads/history",
            "commit C",
            c_tree,
            [b],
        )
        .expect("commit C")
        .detach();
    let d = repo
        .commit_as(
            signature,
            signature,
            "refs/heads/history",
            "commit D",
            d_tree,
            [c],
        )
        .expect("commit D")
        .detach();
    drop(repo);
    (temp, a, d)
}

fn merge_repo() -> (TempDir, gix::ObjectId, gix::ObjectId, gix::ObjectId) {
    let temp = committed_repo(&[("base.txt", b"base\n")]);
    let repo = gix::open(temp.path()).expect("open merge fixture");
    let base_commit = repo.head_id().expect("base commit").detach();
    let base_tree = repo.head_tree_id_or_empty().expect("base tree").detach();
    let first_tree = edited_tree(&repo, base_tree, &[("mainline.txt", b"mainline\n")]);
    let second_tree = edited_tree(&repo, base_tree, &[("topic.txt", b"topic\n")]);
    let merge_tree = edited_tree(
        &repo,
        base_tree,
        &[("mainline.txt", b"mainline\n"), ("topic.txt", b"topic\n")],
    );
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "2 +0000",
    };
    let first_parent = repo
        .commit_as(
            signature,
            signature,
            "refs/heads/main",
            "mainline fixture",
            first_tree,
            [base_commit],
        )
        .expect("commit first parent")
        .detach();
    let second_parent = repo
        .commit_as(
            signature,
            signature,
            "refs/heads/topic",
            "topic fixture",
            second_tree,
            [base_commit],
        )
        .expect("commit second parent")
        .detach();
    let merge_commit = repo
        .commit_as(
            signature,
            signature,
            "refs/heads/review",
            "merge fixture",
            merge_tree,
            [first_parent, second_parent],
        )
        .expect("commit merge")
        .detach();

    let mut index = repo
        .index_from_tree(&merge_tree)
        .expect("create merge index");
    index
        .write(gix::index::write::Options::default())
        .expect("write merge index");
    fs::write(temp.path().join("mainline.txt"), b"mainline\n").expect("write mainline file");
    fs::write(temp.path().join("topic.txt"), b"topic\n").expect("write topic file");
    let git_dir = temp.path().join(".git");
    fs::write(git_dir.join("HEAD"), b"ref: refs/heads/review\n").expect("switch fixture HEAD");
    fs::write(
        git_dir.join("refs/heads/synced"),
        format!("{merge_commit}\n"),
    )
    .expect("write HEAD alias");

    drop(index);
    drop(repo);
    (temp, first_parent, second_parent, merge_commit)
}

fn edited_tree(
    repo: &gix::Repository,
    base_tree_id: gix::ObjectId,
    entries: &[(&str, &[u8])],
) -> gix::ObjectId {
    let base = repo
        .find_tree(base_tree_id)
        .expect("load fixture base tree");
    let mut editor = base.edit().expect("edit fixture tree");
    for (path, contents) in entries {
        let blob = repo
            .write_blob(contents)
            .expect("write fixture blob")
            .detach();
        editor
            .upsert(*path, gix::object::tree::EntryKind::Blob, blob)
            .expect("insert fixture entry");
    }
    editor.write().expect("write fixture tree").detach()
}

#[cfg(unix)]
fn committed_symlink(path: &str, target: &[u8]) -> TempDir {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;

    let temp = initialized_repo();
    let repo = gix::open(temp.path()).expect("open repository");
    let empty = repo.empty_tree();
    let mut editor = empty.edit().expect("tree editor");
    let blob_id = repo.write_blob(target).expect("write link blob").detach();
    editor
        .upsert(path, gix::object::tree::EntryKind::Link, blob_id)
        .expect("insert link");
    symlink(std::ffi::OsStr::from_bytes(target), temp.path().join(path))
        .expect("create worktree link");
    let tree_id = editor.write().expect("write tree").detach();
    let signature = gix::actor::SignatureRef {
        name: b"Githop Test".as_bstr(),
        email: b"githop@example.invalid".as_bstr(),
        time: "1 +0000",
    };
    repo.commit_as(
        signature,
        signature,
        "HEAD",
        "initial link",
        tree_id,
        std::iter::empty::<gix::ObjectId>(),
    )
    .expect("commit link");
    let mut index = repo.index_from_tree(&tree_id).expect("create index");
    index
        .write(gix::index::write::Options::default())
        .expect("write index");
    drop(editor);
    drop(empty);
    drop(repo);
    temp
}
