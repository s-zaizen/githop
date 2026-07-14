use std::{collections::BTreeSet, fmt};

use gix::bstr::ByteSlice;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{
    GitStage, RawPath, RepositoryLoadCancellation, RepositoryLoadError, check_cancelled, git_error,
};
use crate::model::RepoPath;

mod catalog;

const MAX_REF_NAME_BYTES: usize = 4 * 1024;
const MAX_COMMIT_OBJECT_BYTES: u64 = 1024 * 1024;
const MAX_SCANNED_COMPARISON_COMMITS: usize = 2_048;
const MAX_COMPARISON_COMMIT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_COMMIT_SUMMARY_CHARS: usize = 72;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ComparisonBranch {
    CheckedOut,
    LocalBranch(RepoPath),
    DetachedHead(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ComparisonPoint {
    BranchTip,
    Commit(String),
    WorkingTree,
}

impl fmt::Display for ComparisonBranch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CheckedOut => formatter.write_str("Current checkout"),
            Self::LocalBranch(reference) => {
                formatter.write_str(&short_ref_label(reference.as_bytes()))
            }
            Self::DetachedHead(id) => write!(formatter, "Detached HEAD · {}", short_hex(id)),
        }
    }
}

impl fmt::Display for ComparisonPoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BranchTip => formatter.write_str("Tip"),
            Self::Commit(id) => write!(formatter, "Commit {}", short_hex(id)),
            Self::WorkingTree => formatter.write_str("Working Tree"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComparisonSelection {
    branch: ComparisonBranch,
    a: Option<ComparisonPoint>,
    b: Option<ComparisonPoint>,
}

impl Default for ComparisonSelection {
    fn default() -> Self {
        Self::for_branch(ComparisonBranch::CheckedOut)
    }
}

impl ComparisonSelection {
    pub(crate) fn new(branch: ComparisonBranch, a: ComparisonPoint, b: ComparisonPoint) -> Self {
        Self {
            branch,
            a: Some(a),
            b: Some(b),
        }
    }

    pub(crate) fn for_branch(branch: ComparisonBranch) -> Self {
        Self {
            branch,
            a: None,
            b: None,
        }
    }

    pub(crate) fn branch(&self) -> &ComparisonBranch {
        &self.branch
    }

    pub(crate) fn a(&self) -> Option<&ComparisonPoint> {
        self.a.as_ref()
    }

    pub(crate) fn b(&self) -> Option<&ComparisonPoint> {
        self.b.as_ref()
    }

    pub(crate) fn with_a(&self, a: ComparisonPoint) -> Self {
        Self {
            branch: self.branch.clone(),
            a: Some(a),
            b: self.b.clone(),
        }
    }

    pub(crate) fn with_b(&self, b: ComparisonPoint) -> Self {
        Self {
            branch: self.branch.clone(),
            a: self.a.clone(),
            b: Some(b),
        }
    }
}

impl fmt::Display for ComparisonSelection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.branch)?;
        match (&self.a, &self.b) {
            (Some(from), Some(to)) => write!(formatter, " · {from} → {to}"),
            _ => formatter.write_str(" · default range"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComparisonBranchOption {
    branch: ComparisonBranch,
    label: String,
}

impl ComparisonBranchOption {
    pub(crate) fn branch(&self) -> &ComparisonBranch {
        &self.branch
    }

    #[cfg(test)]
    pub(crate) fn detail(&self) -> &str {
        &self.label
    }
}

impl fmt::Display for ComparisonBranchOption {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&middle_elide_columns(&self.label, 15))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComparisonPointOption {
    point: ComparisonPoint,
    label: String,
}

impl ComparisonPointOption {
    pub(crate) fn point(&self) -> &ComparisonPoint {
        &self.point
    }

    #[cfg(test)]
    pub(crate) fn detail(&self) -> &str {
        &self.label
    }
}

impl fmt::Display for ComparisonPointOption {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.point == ComparisonPoint::BranchTip
            && let Some((summary_separator, _)) = self.label.match_indices(" · ").nth(1)
        {
            return formatter.write_str(&self.label[..summary_separator]);
        }
        formatter.write_str(&end_elide_columns(&self.label, 18))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ComparisonCatalog {
    selection: ComparisonSelection,
    branch_options: Vec<ComparisonBranchOption>,
    a_options: Vec<ComparisonPointOption>,
    b_options: Vec<ComparisonPointOption>,
}

impl Default for ComparisonCatalog {
    fn default() -> Self {
        let selection = ComparisonSelection::new(
            ComparisonBranch::CheckedOut,
            ComparisonPoint::BranchTip,
            ComparisonPoint::BranchTip,
        );
        let branch = ComparisonBranchOption {
            branch: ComparisonBranch::CheckedOut,
            label: "Current checkout".to_owned(),
        };
        let tip = ComparisonPointOption {
            point: ComparisonPoint::BranchTip,
            label: "Tip".to_owned(),
        };
        Self {
            selection,
            branch_options: vec![branch],
            a_options: vec![tip.clone()],
            b_options: vec![tip],
        }
    }
}

impl ComparisonCatalog {
    pub(crate) fn selection(&self) -> &ComparisonSelection {
        &self.selection
    }

    pub(crate) fn branch_options(&self) -> &[ComparisonBranchOption] {
        &self.branch_options
    }

    pub(crate) fn a_options(&self) -> &[ComparisonPointOption] {
        &self.a_options
    }

    pub(crate) fn b_options(&self) -> &[ComparisonPointOption] {
        &self.b_options
    }

    pub(crate) fn selected_branch(&self) -> Option<&ComparisonBranchOption> {
        self.branch_options
            .iter()
            .find(|option| option.branch == *self.selection.branch())
    }

    pub(crate) fn selected_a(&self) -> Option<&ComparisonPointOption> {
        let selected = self.selection.a()?;
        self.a_options
            .iter()
            .find(|option| option.point == *selected)
    }

    pub(crate) fn selected_b(&self) -> Option<&ComparisonPointOption> {
        let selected = self.selection.b()?;
        self.b_options
            .iter()
            .find(|option| option.point == *selected)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ResolvedBranch {
    descriptor: ComparisonBranch,
    tip_tree_id: gix::ObjectId,
    tip_commit_id: Option<gix::ObjectId>,
    source_ref: Option<RawPath>,
    label: String,
    checked_out: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ResolvedPoint {
    descriptor: ComparisonPoint,
    tree_id: Option<gix::ObjectId>,
    commit_id: Option<gix::ObjectId>,
    label: String,
}

#[derive(Clone, Debug)]
struct HistoryCommit {
    id: gix::ObjectId,
    summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Comparison {
    selection: ComparisonSelection,
    branch: ResolvedBranch,
    a: ResolvedPoint,
    b: ResolvedPoint,
}

impl Comparison {
    pub(super) fn resolve(
        repo: &gix::Repository,
        requested: &ComparisonSelection,
        cancellation: &RepositoryLoadCancellation,
    ) -> Result<Self, RepositoryLoadError> {
        check_cancelled(cancellation)?;
        let branch = resolve_branch(repo, requested.branch(), cancellation)?;
        let history = first_parent_history(repo, branch.tip_commit_id, cancellation)?;
        let (requested_a, requested_b) = match (requested.a(), requested.b()) {
            (Some(a), Some(b)) => (a.clone(), b.clone()),
            (None, None) => default_points(&history),
            _ => {
                return Err(revision_error(
                    "comparison from and to points must either both be selected or both be reset",
                ));
            }
        };
        if requested_a == ComparisonPoint::WorkingTree
            && requested_b == ComparisonPoint::WorkingTree
        {
            return Err(revision_error(
                "Working Tree cannot be selected for both comparison points",
            ));
        }
        let a = resolve_point(repo, &branch, &history, &requested_a)?;
        let b = resolve_point(repo, &branch, &history, &requested_b)?;
        let selection = ComparisonSelection::new(
            branch.descriptor.clone(),
            a.descriptor.clone(),
            b.descriptor.clone(),
        );
        Ok(Self {
            selection,
            branch,
            a,
            b,
        })
    }

    pub(super) fn a_tree_id(&self) -> Option<gix::ObjectId> {
        self.a.tree_id
    }

    pub(super) fn b_tree_id(&self) -> Option<gix::ObjectId> {
        self.b.tree_id
    }

    pub(super) fn a_is_worktree(&self) -> bool {
        self.a.descriptor == ComparisonPoint::WorkingTree
    }

    pub(super) fn b_is_worktree(&self) -> bool {
        self.b.descriptor == ComparisonPoint::WorkingTree
    }

    pub(super) fn a_label(&self) -> &str {
        &self.a.label
    }

    pub(super) fn b_label(&self) -> &str {
        &self.b.label
    }

    pub(super) fn catalog(
        &self,
        repo: &gix::Repository,
        cancellation: &RepositoryLoadCancellation,
    ) -> Result<ComparisonCatalog, RepositoryLoadError> {
        ComparisonCatalog::discover(repo, self, cancellation)
    }

    pub(super) fn identity(&self) -> Vec<u8> {
        fn bytes(output: &mut Vec<u8>, value: &[u8]) {
            output.extend_from_slice(&(value.len() as u64).to_le_bytes());
            output.extend_from_slice(value);
        }
        fn optional_id(output: &mut Vec<u8>, value: Option<gix::ObjectId>) {
            match value {
                Some(value) => {
                    output.push(1);
                    bytes(output, value.as_bytes());
                }
                None => output.push(0),
            }
        }
        fn point(output: &mut Vec<u8>, point: &ResolvedPoint) {
            match &point.descriptor {
                ComparisonPoint::BranchTip => output.push(0),
                ComparisonPoint::Commit(id) => {
                    output.push(1);
                    bytes(output, id.as_bytes());
                }
                ComparisonPoint::WorkingTree => output.push(2),
            }
            optional_id(output, point.tree_id);
            optional_id(output, point.commit_id);
        }

        let mut output = Vec::with_capacity(256);
        bytes(&mut output, b"githop-comparison-v4");
        match &self.branch.descriptor {
            ComparisonBranch::CheckedOut => output.push(0),
            ComparisonBranch::LocalBranch(reference) => {
                output.push(1);
                bytes(&mut output, reference.as_bytes());
            }
            ComparisonBranch::DetachedHead(id) => {
                output.push(2);
                bytes(&mut output, id.as_bytes());
            }
        }
        optional_id(&mut output, self.branch.tip_commit_id);
        optional_id(&mut output, Some(self.branch.tip_tree_id));
        if let Some(reference) = self.branch.source_ref.as_deref() {
            output.push(1);
            bytes(&mut output, reference);
        } else {
            output.push(0);
        }
        point(&mut output, &self.a);
        point(&mut output, &self.b);
        output
    }
}

fn default_points(history: &[HistoryCommit]) -> (ComparisonPoint, ComparisonPoint) {
    let a = history
        .get(1)
        .map(|commit| ComparisonPoint::Commit(commit.id.to_string()))
        .unwrap_or(ComparisonPoint::BranchTip);
    (a, ComparisonPoint::BranchTip)
}

fn resolve_point(
    repo: &gix::Repository,
    branch: &ResolvedBranch,
    history: &[HistoryCommit],
    point: &ComparisonPoint,
) -> Result<ResolvedPoint, RepositoryLoadError> {
    match point {
        ComparisonPoint::BranchTip => Ok(ResolvedPoint {
            descriptor: ComparisonPoint::BranchTip,
            tree_id: Some(branch.tip_tree_id),
            commit_id: branch.tip_commit_id,
            label: match branch.tip_commit_id {
                Some(id) => format!("{} · Tip @ {}", branch.label, short_oid(id)),
                None => format!("{} · Tip (unborn)", branch.label),
            },
        }),
        ComparisonPoint::Commit(value) => {
            let id = parse_commit_id(repo, value)?;
            if !history.iter().any(|commit| commit.id == id) {
                return Err(revision_error(
                    "the selected commit is not in the selected branch's bounded first-parent history",
                ));
            }
            let tree_id = commit_tree_id(repo, id, "selected commit")?;
            Ok(ResolvedPoint {
                descriptor: ComparisonPoint::Commit(id.to_string()),
                tree_id: Some(tree_id),
                commit_id: Some(id),
                label: format!("{} · {}", branch.label, short_oid(id)),
            })
        }
        ComparisonPoint::WorkingTree if branch.checked_out => Ok(ResolvedPoint {
            descriptor: ComparisonPoint::WorkingTree,
            tree_id: None,
            commit_id: None,
            label: format!("Working Tree · {}", branch.label),
        }),
        ComparisonPoint::WorkingTree => Err(revision_error(
            "Working Tree is available only for the checked-out branch",
        )),
    }
}

fn resolve_branch(
    repo: &gix::Repository,
    requested: &ComparisonBranch,
    cancellation: &RepositoryLoadCancellation,
) -> Result<ResolvedBranch, RepositoryLoadError> {
    check_cancelled(cancellation)?;
    let head = repo
        .head()
        .map_err(|error| git_error(GitStage::Revision, "could not read HEAD", error))?;
    let referent = head.referent_name().map(|name| name.as_bstr().to_vec());
    let head_id = head.id().map(gix::Id::detach);
    let unborn = head.is_unborn();

    match requested {
        ComparisonBranch::CheckedOut => {
            if let Some(reference) = referent.as_deref() {
                let reference = validated_local_ref(&RepoPath::from_git_bytes(reference))?;
                resolve_local_branch(repo, &reference, true, unborn)
            } else {
                let id = head_id
                    .ok_or_else(|| revision_error("detached HEAD does not resolve to a commit"))?;
                resolve_detached_branch(repo, id)
            }
        }
        ComparisonBranch::LocalBranch(reference) => {
            let reference = validated_local_ref(reference)?;
            let checked_out = referent.as_deref() == Some(reference.as_slice());
            resolve_local_branch(repo, &reference, checked_out, checked_out && unborn)
        }
        ComparisonBranch::DetachedHead(value) => {
            if referent.is_some() {
                return Err(revision_error("HEAD is no longer detached"));
            }
            let requested_id = parse_commit_id(repo, value)?;
            if head_id != Some(requested_id) {
                return Err(revision_error("detached HEAD moved after it was selected"));
            }
            resolve_detached_branch(repo, requested_id)
        }
    }
}

fn resolve_local_branch(
    repo: &gix::Repository,
    reference: &[u8],
    checked_out: bool,
    unborn: bool,
) -> Result<ResolvedBranch, RepositoryLoadError> {
    let descriptor = ComparisonBranch::LocalBranch(RepoPath::from_git_bytes(reference));
    let label = short_ref_label(reference);
    if unborn {
        return Ok(ResolvedBranch {
            descriptor,
            tip_tree_id: repo.empty_tree().id,
            tip_commit_id: None,
            source_ref: Some(reference.to_vec()),
            label,
            checked_out,
        });
    }
    let Some(target) = repo
        .try_find_reference(reference.as_bstr())
        .map_err(|error| {
            git_error(
                GitStage::Revision,
                "could not inspect the selected local branch",
                error,
            )
        })?
    else {
        return Err(revision_error("the selected local branch no longer exists"));
    };
    let commit_id = target
        .try_id()
        .ok_or_else(|| revision_error("the selected local branch is symbolic"))?
        .detach();
    ensure_commit_size(repo, commit_id, "selected local branch commit")?;
    let tree_id = commit_tree_id(repo, commit_id, "selected local branch commit")?;
    Ok(ResolvedBranch {
        descriptor,
        tip_tree_id: tree_id,
        tip_commit_id: Some(commit_id),
        source_ref: Some(reference.to_vec()),
        label,
        checked_out,
    })
}

fn resolve_detached_branch(
    repo: &gix::Repository,
    commit_id: gix::ObjectId,
) -> Result<ResolvedBranch, RepositoryLoadError> {
    ensure_commit_size(repo, commit_id, "detached HEAD commit")?;
    let tree_id = commit_tree_id(repo, commit_id, "detached HEAD commit")?;
    Ok(ResolvedBranch {
        descriptor: ComparisonBranch::DetachedHead(commit_id.to_string()),
        tip_tree_id: tree_id,
        tip_commit_id: Some(commit_id),
        source_ref: None,
        label: "Detached HEAD".to_owned(),
        checked_out: true,
    })
}

fn first_parent_history(
    repo: &gix::Repository,
    tip: Option<gix::ObjectId>,
    cancellation: &RepositoryLoadCancellation,
) -> Result<Vec<HistoryCommit>, RepositoryLoadError> {
    let Some(mut id) = tip else {
        return Ok(Vec::new());
    };
    let mut history = Vec::new();
    let mut seen = BTreeSet::new();
    let mut metadata_bytes = 0_u64;
    while history.len() < MAX_SCANNED_COMPARISON_COMMITS && seen.insert(id) {
        check_cancelled(cancellation)?;
        let header = match repo.find_header(id) {
            Ok(header) => header,
            Err(error) if history.is_empty() => {
                return Err(git_error(
                    GitStage::Revision,
                    "could not inspect the selected branch tip",
                    error,
                ));
            }
            Err(_) => break,
        };
        if header.kind() != gix::objs::Kind::Commit
            || header.size() > MAX_COMMIT_OBJECT_BYTES
            || metadata_bytes.saturating_add(header.size()) > MAX_COMPARISON_COMMIT_BYTES
        {
            if history.is_empty() {
                return Err(revision_error(
                    "the selected branch tip exceeds the bounded commit-history limits",
                ));
            }
            break;
        }
        metadata_bytes += header.size();
        let commit = match repo.find_commit(id) {
            Ok(commit) => commit,
            Err(error) if history.is_empty() => {
                return Err(git_error(
                    GitStage::Revision,
                    "could not load the selected branch tip",
                    error,
                ));
            }
            Err(_) => break,
        };
        let next = commit.parent_ids().next().map(gix::Id::detach);
        let summary = commit
            .message()
            .ok()
            .map(|message| sanitize_summary(message.summary().as_ref()))
            .unwrap_or_else(|| "(no summary)".to_owned());
        history.push(HistoryCommit { id, summary });
        let Some(parent) = next else {
            break;
        };
        id = parent;
    }
    Ok(history)
}

fn parse_commit_id(
    repo: &gix::Repository,
    value: &str,
) -> Result<gix::ObjectId, RepositoryLoadError> {
    if value.len() != repo.object_hash().len_in_hex()
        || !value.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(revision_error(
            "the selected commit must be a complete hexadecimal object ID",
        ));
    }
    let id = gix::ObjectId::from_hex(value.as_bytes()).map_err(|error| {
        git_error(
            GitStage::Revision,
            "the selected commit ID is invalid",
            error,
        )
    })?;
    ensure_commit_size(repo, id, "selected commit")?;
    Ok(id)
}

fn validated_local_ref(reference: &RepoPath) -> Result<RawPath, RepositoryLoadError> {
    let reference = reference.as_bytes();
    if reference.len() > MAX_REF_NAME_BYTES || !reference.starts_with(b"refs/heads/") {
        return Err(revision_error(
            "the selected branch is not a bounded local branch reference",
        ));
    }
    gix::refs::FullName::try_from(reference.as_bstr().to_owned())
        .map(|name| name.as_bstr().to_vec())
        .map_err(|error| {
            git_error(
                GitStage::Revision,
                "the selected local branch is not a valid full reference",
                error,
            )
        })
}

fn ensure_commit_size(
    repo: &gix::Repository,
    commit_id: gix::ObjectId,
    context: &str,
) -> Result<(), RepositoryLoadError> {
    let header = repo.find_header(commit_id).map_err(|error| {
        git_error(
            GitStage::Revision,
            &format!("could not inspect the {context}"),
            error,
        )
    })?;
    if header.kind() != gix::objs::Kind::Commit {
        return Err(revision_error(format!(
            "the {context} does not identify a commit"
        )));
    }
    if header.size() > MAX_COMMIT_OBJECT_BYTES {
        return Err(revision_error(format!(
            "the {context} exceeds the {MAX_COMMIT_OBJECT_BYTES}-byte metadata limit"
        )));
    }
    Ok(())
}

fn commit_tree_id(
    repo: &gix::Repository,
    commit_id: gix::ObjectId,
    context: &str,
) -> Result<gix::ObjectId, RepositoryLoadError> {
    repo.find_commit(commit_id)
        .map_err(|error| {
            git_error(
                GitStage::Revision,
                &format!("could not load the {context}"),
                error,
            )
        })?
        .tree_id()
        .map(gix::Id::detach)
        .map_err(|error| {
            git_error(
                GitStage::Revision,
                &format!("could not resolve the {context} tree"),
                error,
            )
        })
}

fn sanitize_summary(raw: &[u8]) -> String {
    let mut output = String::new();
    let mut pending_space = false;
    let mut length = 0_usize;
    for character in String::from_utf8_lossy(raw).chars() {
        if character.is_whitespace() || character.is_control() {
            pending_space = !output.is_empty();
            continue;
        }
        let escaped = is_bidi_control(character).then(|| format!("\\u{{{:X}}}", character as u32));
        let fragment_length = escaped.as_ref().map_or(1, |value| value.chars().count());
        let space_length = usize::from(pending_space && !output.is_empty());
        if length
            .saturating_add(space_length)
            .saturating_add(fragment_length)
            > MAX_COMMIT_SUMMARY_CHARS
        {
            break;
        }
        if space_length == 1 {
            output.push(' ');
            length += 1;
        }
        if let Some(escaped) = escaped {
            output.push_str(&escaped);
        } else {
            output.push(character);
        }
        length += fragment_length;
        pending_space = false;
    }
    if output.is_empty() {
        "(no summary)".to_owned()
    } else {
        output
    }
}

fn is_bidi_control(character: char) -> bool {
    matches!(
        character,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

pub(super) fn short_oid(id: gix::ObjectId) -> String {
    id.to_string().chars().take(8).collect()
}

fn short_hex(value: &str) -> String {
    value.chars().take(8).collect()
}

fn middle_elide_columns(value: &str, max_columns: usize) -> String {
    if UnicodeWidthStr::width(value) <= max_columns {
        return value.to_owned();
    }
    let content = max_columns.saturating_sub(1);
    let prefix = content / 2;
    let suffix = content - prefix;
    let prefix_end = prefix_end_for_width(value, prefix);
    let suffix_start = suffix_start_for_width(value, suffix);
    format!("{}…{}", &value[..prefix_end], &value[suffix_start..])
}

fn end_elide_columns(value: &str, max_columns: usize) -> String {
    if UnicodeWidthStr::width(value) <= max_columns {
        return value.to_owned();
    }
    let end = prefix_end_for_width(value, max_columns.saturating_sub(1));
    format!("{}…", &value[..end])
}

fn prefix_end_for_width(value: &str, max_columns: usize) -> usize {
    let mut columns = 0;
    let mut end = 0;
    for (index, character) in value.char_indices() {
        let width = UnicodeWidthChar::width(character).unwrap_or(0);
        if columns + width > max_columns {
            break;
        }
        columns += width;
        end = index + character.len_utf8();
    }
    end
}

fn suffix_start_for_width(value: &str, max_columns: usize) -> usize {
    let mut columns = 0;
    let mut start = value.len();
    for (index, character) in value.char_indices().rev() {
        let width = UnicodeWidthChar::width(character).unwrap_or(0);
        if columns + width > max_columns {
            break;
        }
        columns += width;
        start = index;
    }
    start
}

pub(super) fn short_ref_label(reference: &[u8]) -> String {
    let short = reference.strip_prefix(b"refs/heads/").unwrap_or(reference);
    RepoPath::from_git_bytes(short).display().to_owned()
}

pub(super) fn revision_error(message: impl Into<String>) -> RepositoryLoadError {
    RepositoryLoadError::Git {
        stage: GitStage::Revision,
        message: message.into(),
    }
}
