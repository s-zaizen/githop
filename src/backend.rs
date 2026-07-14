mod comparison;
mod content;
mod diff;

#[cfg(test)]
mod tests;

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use gix::bstr::ByteSlice;

use self::comparison::Comparison;
#[cfg(test)]
pub(crate) use self::comparison::{
    ComparisonBranch, ComparisonBranchOption, ComparisonPoint, ComparisonPointOption,
};
pub(crate) use self::comparison::{ComparisonCatalog, ComparisonSelection};
use crate::model::{DiffSnapshot, FileId};

const MAX_CHANGED_PATHS: usize = 20_000;
const MAX_DIFF_FILES: usize = 10_000;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ROWS_PER_FILE: usize = 100_000;
const MAX_TOTAL_ROWS: usize = 250_000;
const MAX_TREE_OBJECT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TOTAL_TREE_OBJECT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SCANNED_TREE_OBJECTS: usize = 20_000;
type RawPath = Vec<u8>;

const TERMINAL_PARENT_REASON: &str =
    "Path is below a non-directory worktree entry; nested content was not inspected";

#[derive(Debug, Default)]
struct StatusSanitization {
    forced_paths: BTreeSet<RawPath>,
    blocked_paths: BTreeSet<RawPath>,
}

#[derive(Clone, Debug)]
pub(crate) struct LoadedRepository {
    pub(crate) root: PathBuf,
    pub(crate) snapshot: DiffSnapshot,
    #[allow(dead_code)]
    pub(crate) comparison: ComparisonCatalog,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RepositoryLoadCancellation(Arc<AtomicBool>);

impl RepositoryLoadCancellation {
    pub(crate) fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RepositoryLoadError {
    Discovery { path: PathBuf, message: String },
    BareRepository { path: PathBuf },
    Git { stage: GitStage, message: String },
    FileSystem { path: PathBuf, message: String },
    UnsafeWorktreePath { path: PathBuf },
    TooManyChangedPaths { limit: usize },
    TooManyChangedFiles { limit: usize },
    ConcurrentModification,
    Cancelled,
    WorkerStopped { message: String },
}

impl fmt::Display for RepositoryLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Discovery { path, message } => write!(
                formatter,
                "could not discover a Git repository from {}: {message}",
                path.display()
            ),
            Self::BareRepository { path } => write!(
                formatter,
                "{} is a bare repository and has no working tree to review",
                path.display()
            ),
            Self::Git { stage, message } => write!(formatter, "{stage}: {message}"),
            Self::FileSystem { path, message } => {
                write!(formatter, "could not read {}: {message}", path.display())
            }
            Self::UnsafeWorktreePath { path } => write!(
                formatter,
                "refusing to review a tracked path through a symlinked or external parent: {}",
                path.display()
            ),
            Self::TooManyChangedPaths { limit } => {
                write!(formatter, "repository has more than {limit} changed paths")
            }
            Self::TooManyChangedFiles { limit } => {
                write!(formatter, "repository has more than {limit} changed files")
            }
            Self::ConcurrentModification => formatter.write_str(
                "the comparison refs, index, or working tree changed while the snapshot was loading",
            ),
            Self::Cancelled => formatter.write_str("repository loading was cancelled"),
            Self::WorkerStopped { message } => {
                write!(
                    formatter,
                    "repository loader stopped unexpectedly: {message}"
                )
            }
        }
    }
}

impl std::error::Error for RepositoryLoadError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GitStage {
    Revision,
    Index,
    Status,
    Object,
    Filter,
}

impl fmt::Display for GitStage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Revision => "revision",
            Self::Index => "index",
            Self::Status => "status",
            Self::Object => "object",
            Self::Filter => "filter",
        })
    }
}

pub(crate) async fn load_repository(
    path: PathBuf,
    cancellation: RepositoryLoadCancellation,
) -> Result<LoadedRepository, RepositoryLoadError> {
    load_repository_with_selection(path, ComparisonSelection::default(), cancellation).await
}

pub(crate) async fn load_repository_with_selection(
    path: PathBuf,
    selection: ComparisonSelection,
    cancellation: RepositoryLoadCancellation,
) -> Result<LoadedRepository, RepositoryLoadError> {
    tokio::task::spawn_blocking(move || load_repository_blocking(path, &selection, &cancellation))
        .await
        .map_err(|error| RepositoryLoadError::WorkerStopped {
            message: error.to_string(),
        })?
}

fn load_repository_blocking(
    path: PathBuf,
    selection: &ComparisonSelection,
    cancellation: &RepositoryLoadCancellation,
) -> Result<LoadedRepository, RepositoryLoadError> {
    check_cancelled(cancellation)?;
    let repo = open_repository(&path)?;
    let workdir = repo
        .workdir()
        .ok_or_else(|| RepositoryLoadError::BareRepository { path: path.clone() })?;
    let root = fs::canonicalize(workdir).map_err(|error| file_error(workdir, error))?;
    check_cancelled(cancellation)?;

    let comparison = Comparison::resolve(&repo, selection, cancellation)?;
    let a_tree = comparison
        .a_tree_id()
        .map(|id| load_comparison_tree(&repo, id, "From comparison tree"))
        .transpose()?;
    let b_tree = comparison
        .b_tree_id()
        .map(|id| load_comparison_tree(&repo, id, "To comparison tree"))
        .transpose()?;
    let uses_worktree = comparison.a_is_worktree() || comparison.b_is_worktree();

    let (plan, index, initial_index, initial_worktree) = if uses_worktree {
        let fixed_tree_id = comparison
            .a_tree_id()
            .or_else(|| comparison.b_tree_id())
            .ok_or_else(|| RepositoryLoadError::Git {
                stage: GitStage::Revision,
                message: "a Working Tree comparison requires one fixed tree endpoint".to_owned(),
            })?;
        let fixed_tree = a_tree
            .as_ref()
            .or(b_tree.as_ref())
            .expect("validated Working Tree comparison has one fixed tree");
        validate_tree_objects(&repo, fixed_tree, cancellation)?;
        let index = open_index_fresh(&repo)?;
        let initial_index = index_fingerprint(&index);
        let mut status_index = index.clone();
        let sanitization = sanitize_index_for_status(&repo, &root, &mut status_index)?;
        let mut plan = collect_status(&repo, fixed_tree_id, status_index, cancellation)?;
        plan.apply_sanitization(sanitization)?;
        let sanitization = sanitize_plan_paths(&repo, &root, &plan.paths)?;
        plan.apply_sanitization(sanitization)?;
        let initial_worktree =
            content::capture_worktree_stamp(&repo, &root, &plan.paths, &plan.blocked_paths)?;
        (
            plan,
            Some(index),
            Some(initial_index),
            Some(initial_worktree),
        )
    } else {
        let plan = collect_tree_changes(
            &repo,
            a_tree.as_ref().expect("non-worktree A has a tree"),
            b_tree.as_ref().expect("non-worktree B has a tree"),
            cancellation,
        )?;
        (plan, None, None, None)
    };

    let mut pairs = Vec::with_capacity(plan.paths.len());
    for path in &plan.paths {
        check_cancelled(cancellation)?;
        let mode_hint = index
            .as_ref()
            .and_then(|index| index.entry_by_path(path.as_bstr()))
            .map(|entry| entry.mode.bits());
        let pair = if comparison.a_is_worktree() {
            content::plan_worktree_to_tree(
                &repo,
                b_tree.as_ref().expect("non-worktree B has a tree"),
                &root,
                path,
                mode_hint,
                plan.unsupported.get(path).cloned(),
                plan.blocked_paths.contains(path),
            )?
        } else if comparison.b_is_worktree() {
            content::plan_tree_to_worktree(
                &repo,
                a_tree.as_ref().expect("non-worktree A has a tree"),
                &root,
                path,
                mode_hint,
                plan.unsupported.get(path).cloned(),
                plan.blocked_paths.contains(path),
            )?
        } else {
            content::plan_tree_to_tree(
                a_tree.as_ref().expect("non-worktree A has a tree"),
                b_tree.as_ref().expect("non-worktree B has a tree"),
                path,
            )?
        };
        if let Some(pair) = pair {
            pairs.push(pair);
        }
    }
    if pairs.len() > MAX_DIFF_FILES {
        return Err(RepositoryLoadError::TooManyChangedFiles {
            limit: MAX_DIFF_FILES,
        });
    }

    let mut materializer = content::Materializer::new(&repo, &root, uses_worktree)?;
    let mut files = Vec::with_capacity(pairs.len());
    for pair in pairs {
        check_cancelled(cancellation)?;
        if let Some(file) = materializer.materialize(pair)? {
            files.push(file);
        }
    }
    if files.len() > MAX_DIFF_FILES {
        return Err(RepositoryLoadError::TooManyChangedFiles {
            limit: MAX_DIFF_FILES,
        });
    }
    for (index, file) in files.iter_mut().enumerate() {
        file.id = FileId(index);
    }

    check_cancelled(cancellation)?;
    let current_repo = open_repository(&root)?;
    let current_workdir = current_repo
        .workdir()
        .ok_or_else(|| RepositoryLoadError::BareRepository { path: root.clone() })?;
    let current_root =
        fs::canonicalize(current_workdir).map_err(|error| file_error(current_workdir, error))?;
    if current_root != root {
        return Err(RepositoryLoadError::ConcurrentModification);
    }
    let current_comparison = Comparison::resolve(&current_repo, selection, cancellation)?;
    if current_comparison != comparison {
        return Err(RepositoryLoadError::ConcurrentModification);
    }
    if uses_worktree {
        let fixed_tree_id = current_comparison
            .a_tree_id()
            .or_else(|| current_comparison.b_tree_id())
            .expect("validated comparison has one fixed tree");
        let current_fixed_tree =
            load_comparison_tree(&current_repo, fixed_tree_id, "current comparison tree")?;
        validate_tree_objects(&current_repo, &current_fixed_tree, cancellation)?;
        let current_index = open_index_fresh(&current_repo)?;
        let current_index_fingerprint = index_fingerprint(&current_index);
        let mut current_status_index = current_index.clone();
        let sanitization =
            sanitize_index_for_status(&current_repo, &root, &mut current_status_index)?;
        let mut current_plan = collect_status(
            &current_repo,
            fixed_tree_id,
            current_status_index,
            cancellation,
        )?;
        current_plan.apply_sanitization(sanitization)?;
        let sanitization = sanitize_plan_paths(&current_repo, &root, &current_plan.paths)?;
        current_plan.apply_sanitization(sanitization)?;
        let current_worktree = content::capture_worktree_stamp(
            &current_repo,
            &root,
            &current_plan.paths,
            &current_plan.blocked_paths,
        )?;
        if Some(current_index_fingerprint) != initial_index
            || current_plan != plan
            || Some(current_worktree) != initial_worktree
        {
            return Err(RepositoryLoadError::ConcurrentModification);
        }
    }

    let comparison_catalog = comparison.catalog(&current_repo, cancellation)?;
    let repository = repository_label(&root);
    let root_bytes = os_path_bytes(&root);
    let comparison_identity = comparison.identity();
    let snapshot_id = diff::surface_digest(&root_bytes, &comparison_identity, &files);

    Ok(LoadedRepository {
        root,
        comparison: comparison_catalog,
        snapshot: DiffSnapshot {
            repository,
            base: comparison.a_label().to_owned(),
            head: comparison.b_label().to_owned(),
            snapshot_id,
            files,
        },
    })
}

fn check_cancelled(cancellation: &RepositoryLoadCancellation) -> Result<(), RepositoryLoadError> {
    if cancellation.is_cancelled() {
        Err(RepositoryLoadError::Cancelled)
    } else {
        Ok(())
    }
}

fn open_repository(path: &Path) -> Result<gix::Repository, RepositoryLoadError> {
    fn deny_command_drivers(_: &gix::config::file::Metadata) -> bool {
        false
    }

    // Repository-local filter and diff drivers can execute arbitrary commands while status
    // converts worktree content. Keep repository discovery, config, and attributes isolated,
    // then reject every command-bearing driver section at the gix trust boundary.
    let options = gix::open::Options::isolated()
        .config_overrides([format!("core.bigFileThreshold={MAX_FILE_BYTES}")])
        .filter_config_section(deny_command_drivers);
    let options_by_trust = gix::sec::trust::Mapping {
        full: options.clone(),
        reduced: options,
    };
    gix::ThreadSafeRepository::discover_opts(path, Default::default(), options_by_trust)
        .map(Into::into)
        .map_err(|error| RepositoryLoadError::Discovery {
            path: path.to_owned(),
            message: error.to_string(),
        })
}

fn open_index_fresh(repo: &gix::Repository) -> Result<gix::index::File, RepositoryLoadError> {
    match repo.open_index() {
        Ok(index) => Ok(index),
        Err(error)
            if fs::metadata(repo.index_path())
                .is_err_and(|error| error.kind() == io::ErrorKind::NotFound) =>
        {
            Ok(gix::index::File::from_state(
                gix::index::State::new(repo.object_hash()),
                repo.index_path(),
            ))
        }
        Err(error) => Err(git_error(
            GitStage::Index,
            "could not read the repository index",
            error,
        )),
    }
}

fn index_fingerprint(index: &gix::index::File) -> gix::ObjectId {
    let mut digest = gix::hash::hasher(gix::hash::Kind::Sha256);
    if let Some(checksum) = index.checksum() {
        digest.update(&[1]);
        digest.update(checksum.as_bytes());
    } else {
        digest.update(&[0]);
    }
    digest.update(&(index.entries().len() as u64).to_le_bytes());
    for entry in index.entries() {
        let path = entry.path(index);
        digest.update(&(path.len() as u64).to_le_bytes());
        digest.update(path);
        digest.update(entry.id.as_bytes());
        digest.update(&entry.mode.bits().to_le_bytes());
        digest.update(&entry.flags.bits().to_le_bytes());
    }
    digest
        .try_finalize()
        .expect("SHA-256 finalization cannot report a SHA-1 collision")
}

/// Prevent status from reaching a tracked child through a non-directory parent.
///
/// A worktree can legitimately replace a tracked directory with a symlink or regular file.
/// Remove entries below that terminal path only from the status clone, then force the parent
/// itself into the comparison plan.
/// The original fixed index remains available for fingerprinting and mode hints. A filesystem
/// swap after this check is an unavoidable TOCTOU boundary; bounded content reads repeat the
/// canonical-root check.
fn sanitize_index_for_status(
    repo: &gix::Repository,
    root: &Path,
    index: &mut gix::index::File,
) -> Result<StatusSanitization, RepositoryLoadError> {
    let mut checked = BTreeSet::new();
    let mut terminal = BTreeSet::new();
    let mut blocked_paths = BTreeSet::new();
    let mut remove = Vec::new();

    for (entry_index, entry) in index.entries().iter().enumerate() {
        let path = entry.path(index);
        if terminal_parent_for_path(repo, root, path, &mut checked, &mut terminal)?.is_some() {
            remove.push(entry_index);
            blocked_paths.insert(path.to_vec());
        }
    }
    remove.sort_unstable();
    remove.dedup();
    for entry_index in remove.into_iter().rev() {
        index.remove_entry_at_index(entry_index);
    }
    Ok(StatusSanitization {
        forced_paths: terminal,
        blocked_paths,
    })
}

fn sanitize_plan_paths(
    repo: &gix::Repository,
    root: &Path,
    paths: &BTreeSet<RawPath>,
) -> Result<StatusSanitization, RepositoryLoadError> {
    let mut checked = BTreeSet::new();
    let mut terminal = BTreeSet::new();
    let mut blocked_paths = BTreeSet::new();
    for path in paths {
        if terminal_parent_for_path(repo, root, path, &mut checked, &mut terminal)?.is_some() {
            blocked_paths.insert(path.clone());
        }
    }
    Ok(StatusSanitization {
        forced_paths: terminal,
        blocked_paths,
    })
}

fn terminal_parent_for_path(
    repo: &gix::Repository,
    root: &Path,
    path: &[u8],
    checked: &mut BTreeSet<RawPath>,
    terminal: &mut BTreeSet<RawPath>,
) -> Result<Option<RawPath>, RepositoryLoadError> {
    let mut components = path.split(|byte| *byte == b'/').peekable();
    let mut prefix = Vec::new();
    while let Some(component) = components.next() {
        if components.peek().is_none() {
            break;
        }
        if !prefix.is_empty() {
            prefix.push(b'/');
        }
        prefix.extend_from_slice(component);
        if terminal.contains(&prefix) {
            return Ok(Some(prefix));
        }
        if !checked.insert(prefix.clone()) {
            continue;
        }
        let Some(absolute) = repo.workdir_path(prefix.as_bstr()) else {
            continue;
        };
        let metadata = match fs::symlink_metadata(&absolute) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(file_error(&absolute, error)),
        };
        if !metadata.is_dir() {
            terminal.insert(prefix.clone());
            return Ok(Some(prefix));
        }
        let canonical =
            fs::canonicalize(&absolute).map_err(|error| file_error(&absolute, error))?;
        if !canonical.starts_with(root) {
            return Err(RepositoryLoadError::UnsafeWorktreePath { path: absolute });
        }
    }
    Ok(None)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct StatusPlan {
    paths: BTreeSet<RawPath>,
    unsupported: BTreeMap<RawPath, String>,
    blocked_paths: BTreeSet<RawPath>,
}

impl StatusPlan {
    fn insert_path(&mut self, path: RawPath) -> Result<(), RepositoryLoadError> {
        self.paths.insert(path);
        if self.paths.len() > MAX_CHANGED_PATHS {
            return Err(RepositoryLoadError::TooManyChangedPaths {
                limit: MAX_CHANGED_PATHS,
            });
        }
        Ok(())
    }

    fn apply_sanitization(
        &mut self,
        sanitization: StatusSanitization,
    ) -> Result<(), RepositoryLoadError> {
        for path in sanitization.forced_paths {
            self.insert_path(path)?;
        }
        for path in sanitization.blocked_paths {
            self.insert_path(path.clone())?;
            self.unsupported
                .insert(path.clone(), TERMINAL_PARENT_REASON.to_owned());
            self.blocked_paths.insert(path);
        }
        Ok(())
    }
}

fn collect_status(
    repo: &gix::Repository,
    base_id: gix::ObjectId,
    index: gix::index::File,
    cancellation: &RepositoryLoadCancellation,
) -> Result<StatusPlan, RepositoryLoadError> {
    use gix::status::index_worktree::iter::Summary;

    let iter = repo
        .status(gix::progress::Discard)
        .map_err(|error| {
            git_error(
                GitStage::Status,
                "could not configure repository status",
                error,
            )
        })?
        .head_tree(base_id)
        .index(index.into())
        .untracked_files(gix::status::UntrackedFiles::Files)
        // Do not open nested repositories referenced by possibly hostile submodule metadata.
        .index_worktree_submodules(None)
        // Rename detection is deliberately deferred. The backend compares the fixed base
        // with the final filesystem deterministically and renders renames as D + A.
        .tree_index_track_renames(gix::status::tree_index::TrackRenames::Disabled)
        .index_worktree_rewrites(None)
        .should_interrupt_owned(cancellation.0.clone())
        .into_iter(Vec::<gix::bstr::BString>::new())
        .map_err(|error| git_error(GitStage::Status, "could not start repository status", error))?;

    let mut plan = StatusPlan::default();
    for item in iter {
        let item = item.map_err(|error| {
            if cancellation.is_cancelled() {
                RepositoryLoadError::Cancelled
            } else {
                git_error(GitStage::Status, "could not read repository status", error)
            }
        })?;
        match item {
            gix::status::Item::TreeIndex(change) => match change {
                gix::diff::index::Change::Addition { location, .. }
                | gix::diff::index::Change::Deletion { location, .. }
                | gix::diff::index::Change::Modification { location, .. } => {
                    plan.insert_path(location.as_ref().to_vec())?;
                }
                gix::diff::index::Change::Rewrite {
                    source_location,
                    location,
                    ..
                } => {
                    plan.insert_path(source_location.as_ref().to_vec())?;
                    plan.insert_path(location.as_ref().to_vec())?;
                }
            },
            gix::status::Item::IndexWorktree(change) => {
                let summary = change.summary();
                if summary.is_none() {
                    continue;
                }
                match change {
                    gix::status::index_worktree::Item::Modification { rela_path, .. } => {
                        let path = rela_path.to_vec();
                        plan.insert_path(path.clone())?;
                        if summary == Some(Summary::Conflict) {
                            plan.unsupported.insert(
                                path,
                                "The index contains unresolved conflicts for this path".to_owned(),
                            );
                        }
                    }
                    gix::status::index_worktree::Item::DirectoryContents { entry, .. } => {
                        let path = entry.rela_path.to_vec();
                        plan.insert_path(path)?;
                    }
                    gix::status::index_worktree::Item::Rewrite {
                        source,
                        dirwalk_entry,
                        ..
                    } => {
                        plan.insert_path(source.rela_path().to_vec())?;
                        plan.insert_path(dirwalk_entry.rela_path.to_vec())?;
                    }
                }
            }
        }
    }
    Ok(plan)
}

fn load_comparison_tree<'repo>(
    repo: &'repo gix::Repository,
    id: gix::ObjectId,
    context: &str,
) -> Result<gix::Tree<'repo>, RepositoryLoadError> {
    let header = repo.find_header(id).map_err(|error| {
        git_error(
            GitStage::Object,
            &format!("could not inspect the {context}"),
            error,
        )
    })?;
    if header.kind() != gix::objs::Kind::Tree {
        return Err(tree_limit_error(format!(
            "the {context} does not identify a tree"
        )));
    }
    if header.size() > MAX_TREE_OBJECT_BYTES {
        return Err(tree_limit_error(format!(
            "the {context} exceeds the {MAX_TREE_OBJECT_BYTES}-byte tree-object limit"
        )));
    }
    repo.find_tree(id).map_err(|error| {
        git_error(
            GitStage::Object,
            &format!("could not load the {context}"),
            error,
        )
    })
}

fn validate_tree_objects(
    repo: &gix::Repository,
    tree: &gix::Tree<'_>,
    cancellation: &RepositoryLoadCancellation,
) -> Result<(), RepositoryLoadError> {
    let empty = repo.empty_tree();
    let objects = BoundedTreeObjects::new(repo, &empty, tree);
    let mut visitor = TreeValidationVisitor::new(cancellation);
    let result = gix::diff::tree(
        gix::objs::TreeRefIter::from_bytes(&empty.data, empty.id.kind()),
        gix::objs::TreeRefIter::from_bytes(&tree.data, tree.id.kind()),
        gix::diff::tree::State::default(),
        &objects,
        &mut visitor,
    );
    if let Some(error) = visitor.failure {
        return Err(error);
    }
    if let Some(error) = objects.failure.borrow_mut().take() {
        return Err(error);
    }
    result.map_err(|error| {
        git_error(
            GitStage::Object,
            "could not validate the selected tree traversal",
            error,
        )
    })
}

fn collect_tree_changes(
    repo: &gix::Repository,
    old_tree: &gix::Tree<'_>,
    new_tree: &gix::Tree<'_>,
    cancellation: &RepositoryLoadCancellation,
) -> Result<StatusPlan, RepositoryLoadError> {
    let mut collector = TreeChangeCollector::new(cancellation);
    let objects = BoundedTreeObjects::new(repo, old_tree, new_tree);
    let result = gix::diff::tree(
        gix::objs::TreeRefIter::from_bytes(&old_tree.data, old_tree.id.kind()),
        gix::objs::TreeRefIter::from_bytes(&new_tree.data, new_tree.id.kind()),
        gix::diff::tree::State::default(),
        &objects,
        &mut collector,
    );
    if let Some(error) = collector.failure {
        return Err(error);
    }
    if let Some(error) = objects.failure.borrow_mut().take() {
        return Err(error);
    }
    result.map_err(|error| {
        git_error(
            GitStage::Status,
            "could not compare the selected trees",
            error,
        )
    })?;
    Ok(collector.plan)
}

struct BoundedTreeObjects<'repo> {
    repo: &'repo gix::Repository,
    seen: RefCell<BTreeSet<gix::ObjectId>>,
    bytes: Cell<u64>,
    lookups: Cell<usize>,
    failure: RefCell<Option<RepositoryLoadError>>,
}

impl<'repo> BoundedTreeObjects<'repo> {
    fn new(
        repo: &'repo gix::Repository,
        old_tree: &gix::Tree<'_>,
        new_tree: &gix::Tree<'_>,
    ) -> Self {
        let mut seen = BTreeSet::new();
        let mut bytes = 0_u64;
        for tree in [old_tree, new_tree] {
            if seen.insert(tree.id) {
                bytes = bytes.saturating_add(tree.data.len() as u64);
            }
        }
        Self {
            repo,
            seen: RefCell::new(seen),
            bytes: Cell::new(bytes),
            lookups: Cell::new(0),
            failure: RefCell::new(None),
        }
    }

    fn reject<'a>(&self, message: impl Into<String>) -> Option<gix::objs::Data<'a>> {
        let mut failure = self.failure.borrow_mut();
        if failure.is_none() {
            *failure = Some(tree_limit_error(message));
        }
        None
    }
}

impl gix::objs::Find for BoundedTreeObjects<'_> {
    fn try_find<'a>(
        &self,
        id: &gix::hash::oid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<Option<gix::objs::Data<'a>>, gix::objs::find::Error> {
        if self.failure.borrow().is_some() {
            return Ok(None);
        }
        let lookups = self.lookups.get().saturating_add(1);
        self.lookups.set(lookups);
        if lookups > MAX_SCANNED_TREE_OBJECTS {
            return Ok(self.reject(format!(
                "tree traversal exceeds the {MAX_SCANNED_TREE_OBJECTS}-object lookup limit"
            )));
        }
        if self.seen.borrow_mut().insert(id.to_owned()) {
            let Some(header) = gix::objs::FindHeader::try_header(self.repo, id)? else {
                return Ok(None);
            };
            if header.kind != gix::objs::Kind::Tree {
                return Ok(self.reject("tree traversal encountered a non-tree object"));
            }
            if header.size > MAX_TREE_OBJECT_BYTES {
                return Ok(self.reject(format!(
                    "tree traversal encountered an object above the {MAX_TREE_OBJECT_BYTES}-byte limit"
                )));
            }
            let bytes = self.bytes.get().saturating_add(header.size);
            if bytes > MAX_TOTAL_TREE_OBJECT_BYTES {
                return Ok(self.reject(format!(
                    "tree traversal exceeds the {MAX_TOTAL_TREE_OBJECT_BYTES}-byte aggregate limit"
                )));
            }
            self.bytes.set(bytes);
        }
        gix::objs::Find::try_find(self.repo, id, buffer)
    }
}

fn tree_limit_error(message: impl Into<String>) -> RepositoryLoadError {
    RepositoryLoadError::Git {
        stage: GitStage::Object,
        message: message.into(),
    }
}

struct TreeValidationVisitor<'a> {
    cancellation: &'a RepositoryLoadCancellation,
    tree_entries: usize,
    failure: Option<RepositoryLoadError>,
}

impl<'a> TreeValidationVisitor<'a> {
    fn new(cancellation: &'a RepositoryLoadCancellation) -> Self {
        Self {
            cancellation,
            tree_entries: 0,
            failure: None,
        }
    }
}

impl gix::diff::tree::Visit for TreeValidationVisitor<'_> {
    fn pop_front_tracked_path_and_set_current(&mut self) {}

    fn push_back_tracked_path_component(&mut self, _: &gix::bstr::BStr) {}

    fn push_path_component(&mut self, _: &gix::bstr::BStr) {}

    fn pop_path_component(&mut self) {}

    fn visit(&mut self, change: gix::diff::tree::visit::Change) -> gix::diff::tree::visit::Action {
        use std::ops::ControlFlow;

        if self.cancellation.is_cancelled() {
            self.failure = Some(RepositoryLoadError::Cancelled);
            return ControlFlow::Break(());
        }
        if tree_change(&change) {
            self.tree_entries = self.tree_entries.saturating_add(1);
            if self.tree_entries > MAX_SCANNED_TREE_OBJECTS {
                self.failure = Some(tree_limit_error(format!(
                    "tree traversal exceeds the {MAX_SCANNED_TREE_OBJECTS}-tree-entry limit"
                )));
                return ControlFlow::Break(());
            }
        }
        ControlFlow::Continue(())
    }
}

fn tree_change(change: &gix::diff::tree::visit::Change) -> bool {
    use gix::diff::tree::visit::Change;

    match change {
        Change::Addition { entry_mode, .. } | Change::Deletion { entry_mode, .. } => {
            entry_mode.is_tree()
        }
        Change::Modification {
            previous_entry_mode,
            entry_mode,
            ..
        } => previous_entry_mode.is_tree() || entry_mode.is_tree(),
    }
}

struct TreeChangeCollector<'a> {
    cancellation: &'a RepositoryLoadCancellation,
    path_queue: VecDeque<RawPath>,
    path: RawPath,
    plan: StatusPlan,
    tree_entries: usize,
    failure: Option<RepositoryLoadError>,
}

impl<'a> TreeChangeCollector<'a> {
    fn new(cancellation: &'a RepositoryLoadCancellation) -> Self {
        Self {
            cancellation,
            path_queue: VecDeque::new(),
            path: Vec::new(),
            plan: StatusPlan::default(),
            tree_entries: 0,
            failure: None,
        }
    }

    fn push_component(&mut self, component: &[u8]) {
        if component.is_empty() {
            return;
        }
        if !self.path.is_empty() {
            self.path.push(b'/');
        }
        self.path.extend_from_slice(component);
    }

    fn pop_component(&mut self) {
        if let Some(position) = self.path.iter().rposition(|byte| *byte == b'/') {
            self.path.truncate(position);
        } else {
            self.path.clear();
        }
    }
}

impl gix::diff::tree::Visit for TreeChangeCollector<'_> {
    fn pop_front_tracked_path_and_set_current(&mut self) {
        if let Some(path) = self.path_queue.pop_front() {
            self.path = path;
        }
    }

    fn push_back_tracked_path_component(&mut self, component: &gix::bstr::BStr) {
        self.push_component(component);
        self.path_queue.push_back(self.path.clone());
    }

    fn push_path_component(&mut self, component: &gix::bstr::BStr) {
        self.push_component(component);
    }

    fn pop_path_component(&mut self) {
        self.pop_component();
    }

    fn visit(&mut self, change: gix::diff::tree::visit::Change) -> gix::diff::tree::visit::Action {
        use gix::diff::tree::visit::Change;
        use std::ops::ControlFlow;

        if self.cancellation.is_cancelled() {
            self.failure = Some(RepositoryLoadError::Cancelled);
            return ControlFlow::Break(());
        }
        if tree_change(&change) {
            self.tree_entries = self.tree_entries.saturating_add(1);
            if self.tree_entries > MAX_SCANNED_TREE_OBJECTS {
                self.failure = Some(tree_limit_error(format!(
                    "tree comparison exceeds the {MAX_SCANNED_TREE_OBJECTS}-tree-entry limit"
                )));
                return ControlFlow::Break(());
            }
        }
        let is_leaf_change = match change {
            Change::Addition { entry_mode, .. } | Change::Deletion { entry_mode, .. } => {
                entry_mode.is_no_tree()
            }
            Change::Modification {
                previous_entry_mode,
                entry_mode,
                ..
            } => previous_entry_mode.is_no_tree() || entry_mode.is_no_tree(),
        };
        if is_leaf_change && let Err(error) = self.plan.insert_path(self.path.clone()) {
            self.failure = Some(error);
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }
}

fn repository_label(root: &Path) -> String {
    root.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| root.display().to_string())
}

fn git_error(stage: GitStage, context: &str, error: impl fmt::Display) -> RepositoryLoadError {
    RepositoryLoadError::Git {
        stage,
        message: format!("{context}: {error}"),
    }
}

fn file_error(path: impl AsRef<Path>, error: io::Error) -> RepositoryLoadError {
    RepositoryLoadError::FileSystem {
        path: path.as_ref().to_owned(),
        message: error.to_string(),
    }
}

#[cfg(unix)]
fn os_path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;

    path.as_os_str().as_bytes().to_vec()
}

#[cfg(windows)]
fn os_path_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;

    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(not(any(unix, windows)))]
fn os_path_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}
