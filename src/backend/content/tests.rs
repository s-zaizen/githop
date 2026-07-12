use std::{collections::BTreeSet, fs};

use tempfile::TempDir;

use super::*;

#[cfg(unix)]
#[test]
fn worktree_parent_symlink_cannot_escape_the_canonical_root() {
    use std::os::unix::fs::symlink;

    let temp = initialized_repo();
    let outside = TempDir::new().expect("outside tempdir");
    fs::write(outside.path().join("secret.txt"), b"must not be read\n")
        .expect("write outside file");
    symlink(outside.path(), temp.path().join("escape")).expect("create parent symlink");
    let repo = gix::open(temp.path()).expect("open repository");
    let root = fs::canonicalize(temp.path()).expect("canonical root");

    let entry = inspect_worktree(&repo, &root, b"escape/secret.txt", None)
        .expect("inspect path")
        .expect("unsafe entry is represented");

    assert!(matches!(entry.kind, WorktreeKind::Unsupported { .. }));
    assert_eq!(entry.size, None);
}

#[test]
fn only_a_gitlink_hint_classifies_a_directory_as_a_submodule() {
    let temp = initialized_repo();
    fs::create_dir(temp.path().join("folder")).expect("create directory");
    let repo = gix::open(temp.path()).expect("open repository");
    let root = fs::canonicalize(temp.path()).expect("canonical root");

    for (hint, expected_mode) in [
        (None, 0o040000),
        (Some(0o100644), 0o040000),
        (Some(0o100755), 0o040000),
        (Some(0o160000), 0o160000),
    ] {
        let entry = inspect_worktree(&repo, &root, b"folder", hint)
            .expect("inspect path")
            .expect("directory entry");

        assert!(matches!(entry.kind, WorktreeKind::Directory));
        assert_eq!(entry.mode, expected_mode);
        assert_eq!(is_submodule(Some(entry.mode)), expected_mode == 0o160000);
    }
}

#[test]
fn regular_to_gitlink_type_change_does_not_label_a_blob_as_a_submodule_oid() {
    let temp = initialized_repo();
    let repo = gix::open(temp.path()).expect("open repository");
    let root = fs::canonicalize(temp.path()).expect("canonical root");
    let blob = repo
        .write_blob(b"regular bytes\n")
        .expect("write blob")
        .detach();
    let directory = temp.path().join("entry");
    fs::create_dir(&directory).expect("create gitlink-shaped directory");
    let pair = PlannedPair {
        old: Some(Side {
            path: b"entry".to_vec(),
            entry: HeadEntry {
                id: blob,
                mode: 0o100644,
            },
        }),
        new: Some(Side {
            path: b"entry".to_vec(),
            entry: WorktreeEntry {
                absolute: Some(directory),
                mode: 0o160000,
                size: None,
                kind: WorktreeKind::Directory,
            },
        }),
        unsupported: None,
    };
    let mut materializer = Materializer::new(&repo, &root).expect("materializer");

    let file = materializer
        .materialize(pair)
        .expect("materialize type change")
        .expect("visible change");

    assert!(matches!(
        file.content,
        DiffContent::Unsupported { ref reason } if reason.contains("submodule")
    ));
}

#[test]
fn byte_budget_marks_individual_and_aggregate_overflow() {
    let mut budget = Budget::default();
    assert_eq!(
        budget.reserve(Some(MAX_FILE_BYTES + 1), None),
        Some(MAX_FILE_BYTES)
    );
    assert_eq!(budget.bytes, 0);

    budget.bytes = MAX_TOTAL_BYTES - 2;
    assert_eq!(budget.reserve(Some(1), Some(2)), Some(2));
    assert_eq!(budget.bytes, MAX_TOTAL_BYTES - 2);

    assert_eq!(budget.adjust_new_size(Some(0), 3), Some(2));
    assert_eq!(budget.bytes, MAX_TOTAL_BYTES);
}

#[test]
fn worktree_reads_stop_at_the_per_file_limit() {
    let temp = initialized_repo();
    let path = temp.path().join("large.txt");
    let file = fs::File::create(&path).expect("create sparse file");
    file.set_len(MAX_FILE_BYTES + 1).expect("size sparse file");
    let side = Side {
        path: b"large.txt".to_vec(),
        entry: WorktreeEntry {
            absolute: Some(path),
            mode: 0o100644,
            size: Some(1),
            kind: WorktreeKind::File,
        },
    };

    let root = fs::canonicalize(temp.path()).expect("canonical tempdir");
    assert_eq!(
        {
            let repo = gix::open(temp.path()).expect("open temporary repository");
            let (mut filter, _) = repo.filter_pipeline(None).expect("filter pipeline");
            let index = gix::index::State::new(repo.object_hash());
            read_new_file(&root, &mut filter, &index, Some(&side)).expect("bounded read")
        },
        NewFileRead::TooLarge {
            observed_bytes: MAX_FILE_BYTES + 1,
            processed_bytes: 0,
        }
    );
}

#[test]
fn worktree_stamp_detects_a_candidate_changed_during_loading() {
    let temp = initialized_repo();
    let path = temp.path().join("changing.txt");
    fs::write(&path, b"before\n").expect("write first state");
    let repo = gix::open(temp.path()).expect("open repository");
    let root = fs::canonicalize(temp.path()).expect("canonical root");
    let paths = BTreeSet::from([b"changing.txt".to_vec()]);
    let before =
        capture_worktree_stamp(&repo, &root, &paths, &BTreeSet::new()).expect("first stamp");

    fs::write(&path, b"different-size\n").expect("write second state");
    let after =
        capture_worktree_stamp(&repo, &root, &paths, &BTreeSet::new()).expect("second stamp");

    assert_ne!(before, after);
}

fn initialized_repo() -> TempDir {
    let temp = TempDir::new().expect("tempdir");
    gix::init(temp.path()).expect("initialize repository");
    temp
}
