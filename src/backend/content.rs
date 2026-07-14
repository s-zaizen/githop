#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use gix::bstr::ByteSlice;

use super::{
    GitStage, MAX_FILE_BYTES, MAX_ROWS_PER_FILE, MAX_TOTAL_BYTES, MAX_TOTAL_ROWS, RawPath,
    RepositoryLoadError, diff, file_error, git_error, os_path_bytes,
};
use crate::model::{DiffContent, DiffFile, FileId, FileStatus, RepoPath};

#[derive(Clone, Debug)]
struct TreeEntry {
    id: gix::ObjectId,
    mode: u32,
}

#[derive(Clone, Debug)]
struct WorktreeEntry {
    absolute: Option<PathBuf>,
    mode: u32,
    size: Option<u64>,
    kind: WorktreeKind,
}

#[derive(Clone, Debug)]
enum WorktreeKind {
    File,
    Symlink { target: Vec<u8> },
    Directory,
    Unsupported { reason: String },
}

#[derive(Clone, Debug)]
struct Side<T> {
    path: RawPath,
    entry: T,
}

#[derive(Clone, Debug)]
enum PlannedEntry {
    Tree(TreeEntry),
    Worktree(WorktreeEntry),
}

impl PlannedEntry {
    fn mode(&self) -> u32 {
        match self {
            Self::Tree(entry) => entry.mode,
            Self::Worktree(entry) => entry.mode,
        }
    }

    fn unsupported_reason(&self) -> Option<&str> {
        match self {
            Self::Worktree(WorktreeEntry {
                kind: WorktreeKind::Unsupported { reason },
                ..
            }) => Some(reason),
            Self::Tree(_) | Self::Worktree(_) => None,
        }
    }

    fn is_worktree_directory(&self) -> bool {
        matches!(
            self,
            Self::Worktree(WorktreeEntry {
                kind: WorktreeKind::Directory,
                ..
            })
        )
    }

    fn tree_oid(&self) -> Option<gix::ObjectId> {
        match self {
            Self::Tree(entry) => Some(entry.id),
            Self::Worktree(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct PlannedPair {
    old: Option<Side<PlannedEntry>>,
    new: Option<Side<PlannedEntry>>,
    unsupported: Option<String>,
}

pub(super) fn plan_tree_to_worktree(
    repo: &gix::Repository,
    base_tree: &gix::Tree<'_>,
    root: &Path,
    path: &[u8],
    mode_hint: Option<u32>,
    unsupported: Option<String>,
    block_worktree: bool,
) -> Result<Option<PlannedPair>, RepositoryLoadError> {
    let old = lookup_tree_entry(base_tree, path)?.map(|entry| Side {
        path: path.to_vec(),
        entry: PlannedEntry::Tree(entry),
    });
    let new = if block_worktree {
        None
    } else {
        inspect_worktree(repo, root, path, mode_hint)?.map(|entry| Side {
            path: path.to_vec(),
            entry: PlannedEntry::Worktree(entry),
        })
    };

    Ok(planned_pair(old, new, unsupported))
}

pub(super) fn plan_worktree_to_tree(
    repo: &gix::Repository,
    target_tree: &gix::Tree<'_>,
    root: &Path,
    path: &[u8],
    mode_hint: Option<u32>,
    unsupported: Option<String>,
    block_worktree: bool,
) -> Result<Option<PlannedPair>, RepositoryLoadError> {
    let old = if block_worktree {
        None
    } else {
        inspect_worktree(repo, root, path, mode_hint)?.map(|entry| Side {
            path: path.to_vec(),
            entry: PlannedEntry::Worktree(entry),
        })
    };
    let new = lookup_tree_entry(target_tree, path)?.map(|entry| Side {
        path: path.to_vec(),
        entry: PlannedEntry::Tree(entry),
    });

    Ok(planned_pair(old, new, unsupported))
}

pub(super) fn plan_tree_to_tree(
    old_tree: &gix::Tree<'_>,
    new_tree: &gix::Tree<'_>,
    path: &[u8],
) -> Result<Option<PlannedPair>, RepositoryLoadError> {
    let old = lookup_tree_entry(old_tree, path)?.map(|entry| Side {
        path: path.to_vec(),
        entry: PlannedEntry::Tree(entry),
    });
    let new = lookup_tree_entry(new_tree, path)?.map(|entry| Side {
        path: path.to_vec(),
        entry: PlannedEntry::Tree(entry),
    });

    Ok(planned_pair(old, new, None))
}

fn planned_pair(
    old: Option<Side<PlannedEntry>>,
    new: Option<Side<PlannedEntry>>,
    unsupported: Option<String>,
) -> Option<PlannedPair> {
    (old.is_some() || new.is_some()).then_some(PlannedPair {
        old,
        new,
        unsupported,
    })
}

pub(super) fn capture_worktree_stamp(
    repo: &gix::Repository,
    root: &Path,
    paths: &BTreeSet<RawPath>,
    blocked_paths: &BTreeSet<RawPath>,
) -> Result<BTreeMap<RawPath, Option<Vec<u64>>>, RepositoryLoadError> {
    let mut stamp = BTreeMap::new();
    for path in paths {
        let metadata = if blocked_paths.contains(path) {
            Some(vec![u64::MAX])
        } else {
            match repo.workdir_path(path.as_bstr()) {
                Some(absolute) => safe_worktree_stamp(root, &absolute)?,
                None => None,
            }
        };
        stamp.insert(path.clone(), metadata);
    }
    Ok(stamp)
}

fn safe_worktree_stamp(
    root: &Path,
    absolute: &Path,
) -> Result<Option<Vec<u64>>, RepositoryLoadError> {
    let Some(parent) = absolute.parent() else {
        return Ok(Some(vec![u64::MAX]));
    };
    let canonical_parent = match fs::canonicalize(parent) {
        Ok(parent) => parent,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(file_error(parent, error)),
    };
    if !canonical_parent.starts_with(root) {
        // Do not stat the final component through an external parent. The parent
        // symlink is forced into the plan and receives its own ordinary stamp.
        return Ok(Some(vec![u64::MAX]));
    }
    match fs::symlink_metadata(absolute) {
        Ok(metadata) => Ok(Some(metadata_stamp(&metadata))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(file_error(absolute, error)),
    }
}

#[cfg(unix)]
fn metadata_stamp(metadata: &fs::Metadata) -> Vec<u64> {
    use std::os::unix::fs::MetadataExt;

    vec![
        metadata.dev(),
        metadata.ino(),
        metadata.mode() as u64,
        metadata.len(),
        metadata.mtime() as u64,
        metadata.mtime_nsec() as u64,
        metadata.ctime() as u64,
        metadata.ctime_nsec() as u64,
    ]
}

#[cfg(windows)]
fn metadata_stamp(metadata: &fs::Metadata) -> Vec<u64> {
    use std::os::windows::fs::MetadataExt;

    vec![
        metadata.file_attributes() as u64,
        metadata.creation_time(),
        metadata.last_write_time(),
        metadata.file_size(),
        metadata.volume_serial_number().map(u64::from).unwrap_or(0),
        metadata.file_index().unwrap_or(0),
    ]
}

#[cfg(not(any(unix, windows)))]
fn metadata_stamp(metadata: &fs::Metadata) -> Vec<u64> {
    use std::time::UNIX_EPOCH;

    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    vec![
        metadata.len(),
        modified,
        u64::from(metadata.permissions().readonly()),
    ]
}

pub(super) struct Materializer<'repo> {
    repo: &'repo gix::Repository,
    root: &'repo Path,
    filter: Option<gix::filter::Pipeline<'repo>>,
    filter_index: gix::index::State,
    budget: Budget,
    ids: diff::Ids,
}

impl<'repo> Materializer<'repo> {
    pub(super) fn new(
        repo: &'repo gix::Repository,
        root: &'repo Path,
        uses_worktree: bool,
    ) -> Result<Self, RepositoryLoadError> {
        let filter = uses_worktree
            .then(|| {
                repo.filter_pipeline(None)
                    .map(|(filter, _)| filter)
                    .map_err(|error| {
                        git_error(
                            GitStage::Filter,
                            "could not configure safe worktree normalization",
                            error,
                        )
                    })
            })
            .transpose()?;
        // `convert_to_git` consults this index only for an auto-CRLF binary check. An empty
        // state prevents that callback from loading an arbitrarily large staged blob; the
        // bounded worktree bytes still drive the built-in text detection.
        let filter_index = gix::index::State::new(repo.object_hash());

        Ok(Self {
            repo,
            root,
            filter,
            filter_index,
            budget: Budget::default(),
            ids: diff::Ids::default(),
        })
    }

    pub(super) fn materialize(
        &mut self,
        pair: PlannedPair,
    ) -> Result<Option<DiffFile>, RepositoryLoadError> {
        let status = match (&pair.old, &pair.new) {
            (None, None) => return Ok(None),
            (None, Some(_)) => FileStatus::Added,
            (Some(_), None) => FileStatus::Deleted,
            (Some(_), Some(_)) => FileStatus::Modified,
        };
        let old_path = pair
            .old
            .as_ref()
            .map(|side| RepoPath::from_git_bytes(&side.path));
        let new_path = pair
            .new
            .as_ref()
            .map(|side| RepoPath::from_git_bytes(&side.path));
        let language_path = pair
            .new
            .as_ref()
            .map(|side| side.path.as_slice())
            .or_else(|| pair.old.as_ref().map(|side| side.path.as_slice()))
            .unwrap_or_default();
        let old_mode = pair.old.as_ref().map(|side| side.entry.mode());
        let new_mode = pair.new.as_ref().map(|side| side.entry.mode());

        let mut file = DiffFile {
            id: FileId(usize::MAX),
            old_path,
            new_path,
            status,
            content: DiffContent::Text,
            old_mode,
            new_mode,
            language: diff::language_for_path(language_path),
            additions: 0,
            deletions: 0,
            rows: Vec::new(),
        };

        if let Some(reason) = pair.unsupported {
            file.content = DiffContent::Unsupported { reason };
            return Ok(Some(file));
        }
        if let Some(reason) = pair
            .old
            .as_ref()
            .and_then(|side| side.entry.unsupported_reason())
            .or_else(|| {
                pair.new
                    .as_ref()
                    .and_then(|side| side.entry.unsupported_reason())
            })
        {
            file.content = DiffContent::Unsupported {
                reason: reason.to_owned(),
            };
            return Ok(Some(file));
        }

        let old_is_submodule = is_submodule(old_mode);
        let new_is_submodule = is_submodule(new_mode);
        if old_is_submodule || new_is_submodule {
            let changes_type =
                pair.old.is_some() && !old_is_submodule || pair.new.is_some() && !new_is_submodule;
            if changes_type {
                file.content = unsupported_type_change("submodule");
                return Ok(Some(file));
            }
            file.content = DiffContent::Submodule {
                old_oid: pair
                    .old
                    .as_ref()
                    .filter(|_| old_is_submodule)
                    .and_then(|side| side.entry.tree_oid())
                    .map(|id| id.to_string()),
                new_oid: pair
                    .new
                    .as_ref()
                    .filter(|_| new_is_submodule)
                    .and_then(|side| side.entry.tree_oid())
                    .map(|id| id.to_string()),
            };
            return Ok(Some(file));
        }

        let old_is_symlink = is_symlink(old_mode);
        let new_is_symlink = is_symlink(new_mode);
        if (old_is_symlink || new_is_symlink)
            && (pair.old.is_some() && !old_is_symlink || pair.new.is_some() && !new_is_symlink)
        {
            file.content = unsupported_type_change("symbolic link");
            return Ok(Some(file));
        }
        if pair
            .old
            .as_ref()
            .is_some_and(|side| side.entry.is_worktree_directory())
            || pair
                .new
                .as_ref()
                .is_some_and(|side| side.entry.is_worktree_directory())
        {
            file.content = DiffContent::Unsupported {
                reason: "Untracked directories cannot be represented as a single diff file"
                    .to_owned(),
            };
            return Ok(Some(file));
        }
        if old_mode.is_some_and(|mode| !is_blob(mode) && !old_is_symlink)
            || new_mode.is_some_and(|mode| !is_blob(mode) && !new_is_symlink)
        {
            file.content = DiffContent::Unsupported {
                reason: "This Git entry type is not supported by the diff viewer".to_owned(),
            };
            return Ok(Some(file));
        }

        let old_size = entry_content_size(self.repo, pair.old.as_ref())?;
        let new_size = entry_content_size(self.repo, pair.new.as_ref())?;
        if let Some(limit) = self.budget.reserve(old_size, new_size) {
            file.content = DiffContent::TooLarge {
                old_bytes: old_size,
                new_bytes: new_size,
                limit,
            };
            return Ok(Some(file));
        }

        if old_is_symlink || new_is_symlink {
            let old_target = if old_is_symlink {
                read_symlink_target(self.repo, pair.old.as_ref())?
            } else {
                None
            };
            let new_target = if new_is_symlink {
                read_symlink_target(self.repo, pair.new.as_ref())?
            } else {
                None
            };
            if status == FileStatus::Modified && old_target == new_target && old_mode == new_mode {
                return Ok(None);
            }
            file.content = DiffContent::Symlink {
                old_target,
                new_target,
            };
            return Ok(Some(file));
        }

        let (old, actual_old_size) = match read_entry_file(
            self.repo,
            self.root,
            self.filter.as_mut(),
            &self.filter_index,
            pair.old.as_ref(),
        )? {
            EntryFileRead::Absent => (Vec::new(), None),
            EntryFileRead::Bytes { data, source_bytes } => {
                if let Some(limit) = self.budget.adjust_size(old_size, source_bytes) {
                    file.content = DiffContent::TooLarge {
                        old_bytes: Some(source_bytes),
                        new_bytes: new_size,
                        limit,
                    };
                    return Ok(Some(file));
                }
                (data, Some(source_bytes))
            }
            EntryFileRead::TooLarge {
                observed_bytes,
                processed_bytes,
            } => {
                if processed_bytes > 0 {
                    let _ = self.budget.adjust_size(old_size, processed_bytes);
                }
                file.content = DiffContent::TooLarge {
                    old_bytes: Some(observed_bytes),
                    new_bytes: new_size,
                    limit: MAX_FILE_BYTES,
                };
                return Ok(Some(file));
            }
        };
        let (new, actual_new_size) = match read_entry_file(
            self.repo,
            self.root,
            self.filter.as_mut(),
            &self.filter_index,
            pair.new.as_ref(),
        )? {
            EntryFileRead::Absent => (Vec::new(), None),
            EntryFileRead::Bytes { data, source_bytes } => {
                if let Some(limit) = self.budget.adjust_size(new_size, source_bytes) {
                    file.content = DiffContent::TooLarge {
                        old_bytes: actual_old_size,
                        new_bytes: Some(source_bytes),
                        limit,
                    };
                    return Ok(Some(file));
                }
                (data, Some(source_bytes))
            }
            EntryFileRead::TooLarge {
                observed_bytes,
                processed_bytes,
            } => {
                if processed_bytes > 0 {
                    let _ = self.budget.adjust_size(new_size, processed_bytes);
                }
                file.content = DiffContent::TooLarge {
                    old_bytes: actual_old_size,
                    new_bytes: Some(observed_bytes),
                    limit: MAX_FILE_BYTES,
                };
                return Ok(Some(file));
            }
        };
        if status == FileStatus::Modified && old == new && old_mode == new_mode {
            return Ok(None);
        }
        if looks_binary(&old) || looks_binary(&new) {
            file.content = DiffContent::Binary {
                old_bytes: actual_old_size,
                new_bytes: actual_new_size,
                old_digest: pair.old.as_ref().map(|_| diff::content_digest(&old)),
                new_digest: pair.new.as_ref().map(|_| diff::content_digest(&new)),
            };
            return Ok(Some(file));
        }
        if std::str::from_utf8(&old).is_err() || std::str::from_utf8(&new).is_err() {
            file.content = DiffContent::Unsupported {
                reason: "Text contains bytes that are not valid UTF-8".to_owned(),
            };
            return Ok(Some(file));
        }

        let remaining_rows = MAX_TOTAL_ROWS.saturating_sub(self.budget.rows);
        let row_limit = MAX_ROWS_PER_FILE.min(remaining_rows);
        let text = match diff::build_rows(&old, &new, &mut self.ids, row_limit) {
            Ok(text) => text,
            Err(_) => {
                file.content = DiffContent::Unsupported {
                    reason: format!("Text diff exceeds the {row_limit}-row rendering limit"),
                };
                return Ok(Some(file));
            }
        };
        self.budget.rows += text.rows.len();
        file.additions = text.additions;
        file.deletions = text.deletions;
        file.rows = text.rows;

        if file.rows.is_empty() && status == FileStatus::Modified {
            if let (Some(old_mode), Some(new_mode)) = (old_mode, new_mode)
                && old_mode != new_mode
            {
                file.content = DiffContent::MetadataOnly { old_mode, new_mode };
                return Ok(Some(file));
            }
            return Ok(None);
        }
        Ok(Some(file))
    }
}

fn unsupported_type_change(special_type: &str) -> DiffContent {
    DiffContent::Unsupported {
        reason: format!(
            "File type changed between a {special_type} and another entry type; content preview is unavailable"
        ),
    }
}

fn lookup_tree_entry(
    tree: &gix::Tree<'_>,
    path: &[u8],
) -> Result<Option<TreeEntry>, RepositoryLoadError> {
    let components = path
        .split(|byte| *byte == b'/')
        .map(gix::bstr::BString::from);
    tree.lookup_entry(components)
        .map(|entry| {
            entry.map(|entry| TreeEntry {
                id: entry.object_id(),
                mode: u32::from(entry.mode().value()),
            })
        })
        .map_err(|error| {
            git_error(
                GitStage::Object,
                "could not inspect a path in a comparison tree",
                error,
            )
        })
}

fn inspect_worktree(
    repo: &gix::Repository,
    root: &Path,
    path: &[u8],
    mode_hint: Option<u32>,
) -> Result<Option<WorktreeEntry>, RepositoryLoadError> {
    let Some(absolute) = repo.workdir_path(path.as_bstr()) else {
        return Ok(Some(WorktreeEntry {
            absolute: None,
            mode: mode_hint.unwrap_or(0),
            size: None,
            kind: WorktreeKind::Unsupported {
                reason: "This Git path cannot be represented on the current platform".to_owned(),
            },
        }));
    };
    let Some(parent) = absolute.parent() else {
        return Ok(Some(outside_worktree_entry(absolute, mode_hint)));
    };
    let canonical_parent = match fs::canonicalize(parent) {
        Ok(parent) => parent,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(file_error(parent, error)),
    };
    if !canonical_parent.starts_with(root) {
        return Ok(Some(outside_worktree_entry(absolute, mode_hint)));
    }
    let metadata = match fs::symlink_metadata(&absolute) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(file_error(&absolute, error)),
    };
    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        let target = fs::read_link(&absolute).map_err(|error| file_error(&absolute, error))?;
        let target = os_path_bytes(&target);
        return Ok(Some(WorktreeEntry {
            absolute: Some(absolute),
            mode: 0o120000,
            size: Some(target.len() as u64),
            kind: WorktreeKind::Symlink { target },
        }));
    }
    if file_type.is_file() {
        let canonical =
            fs::canonicalize(&absolute).map_err(|error| file_error(&absolute, error))?;
        if !canonical.starts_with(root) {
            return Ok(Some(outside_worktree_entry(absolute, mode_hint)));
        }
        return Ok(Some(WorktreeEntry {
            absolute: Some(canonical),
            mode: regular_file_mode(&metadata, mode_hint),
            size: Some(metadata.len()),
            kind: WorktreeKind::File,
        }));
    }
    if file_type.is_dir() {
        let canonical =
            fs::canonicalize(&absolute).map_err(|error| file_error(&absolute, error))?;
        if !canonical.starts_with(root) {
            return Ok(Some(outside_worktree_entry(absolute, mode_hint)));
        }
        return Ok(Some(WorktreeEntry {
            absolute: Some(canonical),
            mode: if is_submodule(mode_hint) {
                0o160000
            } else {
                0o040000
            },
            size: None,
            kind: WorktreeKind::Directory,
        }));
    }
    Ok(Some(WorktreeEntry {
        absolute: Some(absolute),
        mode: 0,
        size: None,
        kind: WorktreeKind::Unsupported {
            reason: "Git cannot review this filesystem entry type".to_owned(),
        },
    }))
}

fn outside_worktree_entry(absolute: PathBuf, mode_hint: Option<u32>) -> WorktreeEntry {
    WorktreeEntry {
        absolute: Some(absolute),
        mode: mode_hint.unwrap_or(0),
        size: None,
        kind: WorktreeKind::Unsupported {
            reason: "The worktree path resolves outside the repository root".to_owned(),
        },
    }
}

#[cfg(unix)]
fn regular_file_mode(metadata: &fs::Metadata, _mode_hint: Option<u32>) -> u32 {
    use std::os::unix::fs::PermissionsExt;

    if metadata.permissions().mode() & 0o111 == 0 {
        0o100644
    } else {
        0o100755
    }
}

#[cfg(not(unix))]
fn regular_file_mode(_metadata: &fs::Metadata, mode_hint: Option<u32>) -> u32 {
    match mode_hint {
        Some(0o100755) => 0o100755,
        _ => 0o100644,
    }
}

fn entry_content_size(
    repo: &gix::Repository,
    side: Option<&Side<PlannedEntry>>,
) -> Result<Option<u64>, RepositoryLoadError> {
    let Some(side) = side else {
        return Ok(None);
    };
    if is_submodule(Some(side.entry.mode())) {
        return Ok(None);
    }
    match &side.entry {
        PlannedEntry::Tree(entry) => repo
            .find_header(entry.id)
            .map(|header| Some(header.size()))
            .map_err(|error| {
                git_error(
                    GitStage::Object,
                    "could not inspect an object from a comparison tree",
                    error,
                )
            }),
        PlannedEntry::Worktree(entry) => Ok(entry.size),
    }
}

fn read_symlink_target(
    repo: &gix::Repository,
    side: Option<&Side<PlannedEntry>>,
) -> Result<Option<Vec<u8>>, RepositoryLoadError> {
    let Some(side) = side else {
        return Ok(None);
    };
    match &side.entry {
        PlannedEntry::Tree(entry) => repo
            .find_blob(entry.id)
            .map(|mut blob| Some(blob.take_data()))
            .map_err(|error| {
                git_error(
                    GitStage::Object,
                    "could not read a symbolic-link target from a comparison tree",
                    error,
                )
            }),
        PlannedEntry::Worktree(WorktreeEntry {
            kind: WorktreeKind::Symlink { target },
            ..
        }) => Ok(Some(target.clone())),
        PlannedEntry::Worktree(_) => Ok(None),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum EntryFileRead {
    Absent,
    Bytes {
        data: Vec<u8>,
        source_bytes: u64,
    },
    TooLarge {
        observed_bytes: u64,
        processed_bytes: u64,
    },
}

fn read_entry_file(
    repo: &gix::Repository,
    root: &Path,
    filter: Option<&mut gix::filter::Pipeline<'_>>,
    filter_index: &gix::index::State,
    side: Option<&Side<PlannedEntry>>,
) -> Result<EntryFileRead, RepositoryLoadError> {
    let Some(side) = side else {
        return Ok(EntryFileRead::Absent);
    };
    match &side.entry {
        PlannedEntry::Tree(entry) if is_blob(entry.mode) => repo
            .find_blob(entry.id)
            .map(|mut blob| {
                let data = blob.take_data();
                EntryFileRead::Bytes {
                    source_bytes: data.len() as u64,
                    data,
                }
            })
            .map_err(|error| {
                git_error(
                    GitStage::Object,
                    "could not read a blob from a comparison tree",
                    error,
                )
            }),
        PlannedEntry::Tree(_) => Ok(EntryFileRead::Absent),
        PlannedEntry::Worktree(entry) => {
            let filter = filter.ok_or_else(|| RepositoryLoadError::Git {
                stage: GitStage::Filter,
                message: "worktree normalization was not initialized".to_owned(),
            })?;
            read_worktree_file(root, filter, filter_index, &side.path, entry)
        }
    }
}

fn read_worktree_file(
    root: &Path,
    filter: &mut gix::filter::Pipeline<'_>,
    filter_index: &gix::index::State,
    relative: &[u8],
    entry: &WorktreeEntry,
) -> Result<EntryFileRead, RepositoryLoadError> {
    use std::io::Read as _;

    let WorktreeKind::File = &entry.kind else {
        return Ok(EntryFileRead::Absent);
    };
    let Some(path) = entry.absolute.as_ref() else {
        return Ok(EntryFileRead::Absent);
    };
    let file = fs::File::open(path).map_err(|error| file_error(path, error))?;
    let opened_metadata = file.metadata().map_err(|error| file_error(path, error))?;
    let path_metadata = fs::symlink_metadata(path).map_err(|error| file_error(path, error))?;
    if path_metadata.file_type().is_symlink()
        || !path_metadata.is_file()
        || !same_file(&opened_metadata, &path_metadata)
    {
        return Err(RepositoryLoadError::UnsafeWorktreePath {
            path: path.to_owned(),
        });
    }
    let canonical = fs::canonicalize(path).map_err(|error| file_error(path, error))?;
    if !canonical.starts_with(root) {
        return Err(RepositoryLoadError::UnsafeWorktreePath {
            path: path.to_owned(),
        });
    }
    let observed_size = opened_metadata.len();
    if observed_size > MAX_FILE_BYTES {
        return Ok(EntryFileRead::TooLarge {
            observed_bytes: observed_size,
            processed_bytes: 0,
        });
    }

    let mut raw = Vec::with_capacity(observed_size as usize);
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|error| file_error(path, error))?;
    if raw.len() as u64 > MAX_FILE_BYTES {
        let current_size = fs::metadata(path)
            .map(|metadata| metadata.len())
            .unwrap_or(raw.len() as u64)
            .max(raw.len() as u64);
        return Ok(EntryFileRead::TooLarge {
            observed_bytes: current_size,
            processed_bytes: raw.len() as u64,
        });
    }
    let source_bytes = raw.len() as u64;
    let relative_path = gix::path::from_bstr(relative.as_bstr());
    let converted = filter
        .convert_to_git(
            std::io::Cursor::new(raw),
            relative_path.as_ref(),
            filter_index,
        )
        .map_err(|error| {
            git_error(
                GitStage::Filter,
                "could not normalize worktree content",
                error,
            )
        })?;
    let mut bytes = Vec::with_capacity(observed_size as usize);
    converted
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| file_error(path, error))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        let current_size = fs::metadata(path)
            .map(|metadata| metadata.len())
            .unwrap_or(bytes.len() as u64)
            .max(bytes.len() as u64);
        return Ok(EntryFileRead::TooLarge {
            observed_bytes: current_size,
            processed_bytes: source_bytes,
        });
    }
    Ok(EntryFileRead::Bytes {
        data: bytes,
        source_bytes,
    })
}

#[cfg(unix)]
fn same_file(left: &fs::Metadata, right: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;

    left.dev() == right.dev() && left.ino() == right.ino()
}

#[cfg(windows)]
fn same_file(left: &fs::Metadata, right: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    left.volume_serial_number() == right.volume_serial_number()
        && left.file_index() == right.file_index()
        && left.file_index().is_some()
}

#[cfg(not(any(unix, windows)))]
fn same_file(left: &fs::Metadata, right: &fs::Metadata) -> bool {
    left.len() == right.len()
        && left.modified().ok() == right.modified().ok()
        && left.permissions().readonly() == right.permissions().readonly()
}

fn looks_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8_000).any(|byte| *byte == 0)
}

fn is_blob(mode: u32) -> bool {
    mode & 0o170000 == 0o100000
}

fn is_symlink(mode: Option<u32>) -> bool {
    mode.is_some_and(|mode| mode & 0o170000 == 0o120000)
}

fn is_submodule(mode: Option<u32>) -> bool {
    mode.is_some_and(|mode| mode & 0o170000 == 0o160000)
}

#[derive(Default)]
struct Budget {
    bytes: u64,
    rows: usize,
}

impl Budget {
    /// Reserve source bytes processed while materializing this snapshot.
    ///
    /// Charges intentionally remain even when a status candidate later collapses to
    /// no visible diff, keeping total repository processing bounded.
    fn reserve(&mut self, old: Option<u64>, new: Option<u64>) -> Option<u64> {
        if old.is_some_and(|bytes| bytes > MAX_FILE_BYTES)
            || new.is_some_and(|bytes| bytes > MAX_FILE_BYTES)
        {
            return Some(MAX_FILE_BYTES);
        }
        let requested = old.unwrap_or(0).saturating_add(new.unwrap_or(0));
        let remaining = MAX_TOTAL_BYTES.saturating_sub(self.bytes);
        if requested > remaining {
            return Some(remaining);
        }
        self.bytes += requested;
        None
    }

    fn adjust_size(&mut self, reserved: Option<u64>, actual: u64) -> Option<u64> {
        let reserved = reserved.unwrap_or(0);
        if actual <= reserved {
            self.bytes -= reserved - actual;
            return None;
        }
        let additional = actual - reserved;
        let remaining = MAX_TOTAL_BYTES.saturating_sub(self.bytes);
        if additional > remaining {
            self.bytes = MAX_TOTAL_BYTES;
            return Some(remaining);
        }
        self.bytes += additional;
        None
    }
}
