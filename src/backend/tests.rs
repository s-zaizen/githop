use std::fs;

use gix::bstr::ByteSlice;
use tempfile::TempDir;

use super::*;
use crate::model::{DiffContent, FileStatus, LineKind};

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
fn committed_feature_changes_are_compared_from_the_configured_upstream_merge_base() {
    let (temp, base_commit, feature_commit) = feature_repo("refs/heads/main", false);

    let loaded = load_blocking(temp.path().to_owned()).expect("load feature comparison");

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
        format!("origin/main · merge-base {}", short_oid(base_commit))
    );
    assert_eq!(
        loaded.snapshot.head,
        format!("feature @ {} + Working Tree", short_oid(feature_commit))
    );
}

#[test]
fn a_same_name_upstream_defers_to_the_remote_default_branch() {
    let (temp, base_commit, _) = feature_repo("refs/heads/feature", true);

    let loaded = load_blocking(temp.path().to_owned()).expect("load feature comparison");

    assert_eq!(loaded.snapshot.files.len(), 1);
    assert_eq!(
        loaded.snapshot.base,
        format!("origin/HEAD · merge-base {}", short_oid(base_commit))
    );
}

#[test]
fn a_conventional_same_name_upstream_stays_deferred_until_after_local_bases() {
    let (temp, base_commit, feature_commit) = feature_repo("refs/heads/feature", false);
    let git_dir = temp.path().join(".git");
    fs::write(git_dir.join("HEAD"), b"ref: refs/heads/develop\n").expect("switch to develop");
    fs::write(
        git_dir.join("refs/heads/develop"),
        format!("{feature_commit}\n"),
    )
    .expect("write local develop");
    fs::write(git_dir.join("refs/heads/main"), format!("{base_commit}\n"))
        .expect("write local main");
    fs::remove_file(git_dir.join("refs/remotes/origin/main")).expect("remove remote main");
    fs::write(
        git_dir.join("refs/remotes/origin/develop"),
        format!("{feature_commit}\n"),
    )
    .expect("write remote develop");
    let config_path = git_dir.join("config");
    let mut config = fs::read(&config_path).expect("read fixture config");
    config.extend_from_slice(
        b"[branch \"develop\"]\n\tremote = origin\n\tmerge = refs/heads/develop\n",
    );
    fs::write(config_path, config).expect("write develop config");

    let loaded = load_blocking(temp.path().to_owned()).expect("load develop comparison");

    assert_eq!(loaded.snapshot.files.len(), 1);
    assert_eq!(
        loaded.snapshot.base,
        format!("main · merge-base {}", short_oid(base_commit))
    );
}

#[test]
fn a_non_origin_remote_is_discovered_without_branch_upstream_configuration() {
    let (temp, base_commit, _) = feature_repo_with_remote(None, "upstream", true);

    let loaded = load_blocking(temp.path().to_owned()).expect("load feature comparison");

    assert_eq!(loaded.snapshot.files.len(), 1);
    assert_eq!(
        loaded.snapshot.base,
        format!("upstream/HEAD · merge-base {}", short_oid(base_commit))
    );
}

#[test]
fn multiple_non_origin_remotes_do_not_guess_an_arbitrary_default() {
    let (temp, base_commit, feature_commit) = feature_repo_with_remote(None, "upstream", true);
    let git_dir = temp.path().join(".git");
    fs::write(git_dir.join("refs/heads/main"), format!("{base_commit}\n"))
        .expect("write local main");
    let alice_refs = git_dir.join("refs/remotes/alice");
    fs::create_dir_all(&alice_refs).expect("create alice refs");
    fs::write(alice_refs.join("main"), format!("{feature_commit}\n")).expect("write alice main");
    fs::write(alice_refs.join("HEAD"), b"ref: refs/remotes/alice/main\n")
        .expect("write alice HEAD");
    let config_path = git_dir.join("config");
    let mut config = fs::read(&config_path).expect("read fixture config");
    config.extend_from_slice(
        b"[remote \"alice\"]\n\turl = https://example.invalid/alice\n\tfetch = +refs/heads/*:refs/remotes/alice/*\n",
    );
    fs::write(config_path, config).expect("write alice config");

    let loaded = load_blocking(temp.path().to_owned()).expect("load unambiguous local base");

    assert_eq!(loaded.snapshot.files.len(), 1);
    assert_eq!(
        loaded.snapshot.base,
        format!("main · merge-base {}", short_oid(base_commit))
    );
}

#[test]
fn a_malformed_fetch_refspec_is_reported_instead_of_changing_the_base_policy() {
    let (temp, _, _) = feature_repo("refs/heads/main", false);
    append_repository_config(
        &temp,
        b"[remote \"origin\"]\n\tfetch = ^refs/heads/*:refs/remotes/origin/*\n",
    );

    let error = load_blocking(temp.path().to_owned()).expect_err("reject malformed refspec");

    assert!(matches!(
        error,
        RepositoryLoadError::Git {
            stage: GitStage::Revision,
            ref message,
        } if message.contains("configured fetch refspec is invalid")
    ));
}

#[test]
fn an_ambiguous_fetch_mapping_is_rejected_instead_of_picking_the_first_base() {
    let (temp, _, _) = feature_repo("refs/heads/main", false);
    append_repository_config(
        &temp,
        b"[remote \"origin\"]\n\tfetch = +refs/heads/*:refs/remotes/alternate/*\n",
    );

    let error = load_blocking(temp.path().to_owned()).expect_err("reject ambiguous mapping");

    assert!(matches!(
        error,
        RepositoryLoadError::Git {
            stage: GitStage::Revision,
            ref message,
        } if message.contains("maps to multiple tracking references")
    ));
}

#[test]
fn branch_commits_and_local_edits_are_composed_into_one_final_comparison() {
    let (temp, _, _) = feature_repo("refs/heads/main", false);
    fs::write(temp.path().join("tracked.txt"), b"feature\nlocal\n").expect("write local edit");

    let loaded = load_blocking(temp.path().to_owned()).expect("load composed comparison");
    let file = loaded.snapshot.files.first().expect("changed file");

    assert_eq!(file.additions, 2);
    assert_eq!(file.deletions, 1);
    assert!(
        file.rows
            .iter()
            .any(|row| row.kind == LineKind::Added && row.text == "local")
    );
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
        .block_on(load_repository(
            temp.path().to_owned(),
            RepositoryLoadCancellation::default(),
        ))
        .expect("load through worker");

    assert_eq!(loaded.snapshot.files.len(), 1);
}

#[test]
fn a_cancelled_request_stops_before_repository_work() {
    let temp = initialized_repo();
    let cancellation = RepositoryLoadCancellation::default();
    cancellation.cancel();

    let error = load_repository_blocking(temp.path().to_owned(), &cancellation)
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
    load_repository_blocking(path, &RepositoryLoadCancellation::default())
}

fn short_oid(id: gix::ObjectId) -> String {
    id.to_string().chars().take(8).collect()
}

fn append_repository_config(repository: &TempDir, extra: &[u8]) {
    let config_path = repository.path().join(".git/config");
    let mut config = fs::read(&config_path).expect("read repository config");
    config.extend_from_slice(extra);
    fs::write(config_path, config).expect("append repository config");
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

fn feature_repo(
    upstream_merge: &str,
    remote_head: bool,
) -> (TempDir, gix::ObjectId, gix::ObjectId) {
    feature_repo_with_remote(Some(upstream_merge), "origin", remote_head)
}

fn feature_repo_with_remote(
    upstream_merge: Option<&str>,
    remote_name: &str,
    remote_head: bool,
) -> (TempDir, gix::ObjectId, gix::ObjectId) {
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
    let remote_dir = git_dir.join("refs/remotes").join(remote_name);
    fs::create_dir_all(&remote_dir).expect("create remote refs");
    fs::write(remote_dir.join("main"), format!("{base_commit}\n")).expect("write remote main");
    fs::write(remote_dir.join("feature"), format!("{feature_commit}\n"))
        .expect("write remote feature");
    if remote_head {
        fs::write(
            remote_dir.join("HEAD"),
            format!("ref: refs/remotes/{remote_name}/main\n"),
        )
        .expect("write remote HEAD");
    }
    let config_path = git_dir.join("config");
    let mut config = fs::read(&config_path).expect("read fixture config");
    config.extend_from_slice(
        format!(
            "\n[remote \"{remote_name}\"]\n\turl = https://example.invalid/repository\n\tfetch = +refs/heads/*:refs/remotes/{remote_name}/*\n"
        )
        .as_bytes(),
    );
    if let Some(upstream_merge) = upstream_merge {
        config.extend_from_slice(
            format!("[branch \"feature\"]\n\tremote = {remote_name}\n\tmerge = {upstream_merge}\n")
                .as_bytes(),
        );
    }
    fs::write(config_path, config).expect("write fixture config");

    drop(index);
    drop(editor);
    drop(base_tree);
    drop(repo);
    (temp, base_commit, feature_commit)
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
