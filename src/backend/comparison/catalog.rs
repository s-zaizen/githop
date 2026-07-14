use std::collections::BTreeSet;

use gix::bstr::ByteSlice;

use super::super::{
    GitStage, RepositoryLoadCancellation, RepositoryLoadError, check_cancelled, git_error,
};
use super::{
    Comparison, ComparisonBranch, ComparisonBranchOption, ComparisonCatalog, ComparisonPoint,
    ComparisonPointOption, HistoryCommit, MAX_REF_NAME_BYTES, ensure_commit_size,
    first_parent_history, short_oid, short_ref_label,
};
use crate::model::RepoPath;

const MAX_COMPARISON_REFS: usize = 64;
const MAX_SCANNED_COMPARISON_REFS: usize = 4_096;
const MAX_COMPARISON_COMMITS: usize = 128;

impl ComparisonCatalog {
    pub(super) fn discover(
        repo: &gix::Repository,
        comparison: &Comparison,
        cancellation: &RepositoryLoadCancellation,
    ) -> Result<Self, RepositoryLoadError> {
        let mut branch_options = local_branch_options(repo, comparison, cancellation)?;
        retain_selected_branch(&mut branch_options, comparison);

        let history = first_parent_history(repo, comparison.branch.tip_commit_id, cancellation)?;
        let mut point_options = history_options(&history);
        retain_selected_point(&mut point_options, &comparison.a, &history);
        retain_selected_point(&mut point_options, &comparison.b, &history);

        let a_options = point_options.clone();
        let b_options = point_options;
        let catalog = Self {
            selection: comparison.selection.clone(),
            branch_options,
            a_options,
            b_options,
        };
        debug_assert!(catalog.selected_branch().is_some());
        debug_assert!(
            comparison.a.descriptor == ComparisonPoint::WorkingTree
                || catalog.selected_a().is_some()
        );
        debug_assert!(
            comparison.b.descriptor == ComparisonPoint::WorkingTree
                || catalog.selected_b().is_some()
        );
        Ok(catalog)
    }
}

fn local_branch_options(
    repo: &gix::Repository,
    comparison: &Comparison,
    cancellation: &RepositoryLoadCancellation,
) -> Result<Vec<ComparisonBranchOption>, RepositoryLoadError> {
    let head = repo
        .head()
        .map_err(|error| git_error(GitStage::Revision, "could not read HEAD", error))?;
    let current_ref = head.referent_name().and_then(|name| {
        let name = name.as_bstr();
        (name.len() <= MAX_REF_NAME_BYTES && name.starts_with(b"refs/heads/"))
            .then(|| name.to_vec())
    });
    let detached_id = (current_ref.is_none() && !head.is_unborn())
        .then(|| head.id().map(gix::Id::detach))
        .flatten();
    let current_is_unborn = head.is_unborn();
    let mut names = BTreeSet::new();
    let mut scanned = 0_usize;
    if let Ok(platform) = repo.references()
        && let Ok(local) = platform.local_branches()
    {
        for reference in local {
            check_cancelled(cancellation)?;
            if scanned == MAX_SCANNED_COMPARISON_REFS {
                break;
            }
            scanned += 1;
            let Ok(reference) = reference else {
                continue;
            };
            let name = reference.name().as_bstr();
            if name.len() > MAX_REF_NAME_BYTES || !name.starts_with(b"refs/heads/") {
                continue;
            }
            let name = name.to_vec();
            if names.insert(name) && names.len() > MAX_COMPARISON_REFS {
                names.pop_last();
            }
        }
    }
    if let Some(reference) = comparison.branch.source_ref.as_ref() {
        names.insert(reference.clone());
    }
    if let Some(reference) = current_ref.as_ref() {
        names.insert(reference.clone());
    }

    let mut options = Vec::with_capacity(names.len().saturating_add(1));
    if let Some(id) = detached_id {
        options.push(ComparisonBranchOption {
            branch: ComparisonBranch::DetachedHead(id.to_string()),
            label: format!("Detached HEAD · {}", short_oid(id)),
        });
    }
    for name in names {
        check_cancelled(cancellation)?;
        let is_current = current_ref.as_deref() == Some(name.as_slice());
        let is_unborn_current = is_current && current_is_unborn;
        if !is_unborn_current {
            let Ok(Some(reference)) = repo.try_find_reference(name.as_bstr()) else {
                continue;
            };
            let Some(id) = reference.try_id().map(gix::Id::detach) else {
                continue;
            };
            if ensure_commit_size(repo, id, "local branch commit").is_err() {
                continue;
            }
        }
        options.push(ComparisonBranchOption {
            branch: ComparisonBranch::LocalBranch(RepoPath::from_git_bytes(&name)),
            label: short_ref_label(&name),
        });
    }
    Ok(options)
}

fn retain_selected_branch(options: &mut Vec<ComparisonBranchOption>, comparison: &Comparison) {
    if options
        .iter()
        .any(|option| option.branch == comparison.branch.descriptor)
    {
        return;
    }
    options.push(ComparisonBranchOption {
        branch: comparison.branch.descriptor.clone(),
        label: comparison.branch.label.clone(),
    });
}

fn history_options(history: &[HistoryCommit]) -> Vec<ComparisonPointOption> {
    let mut options = Vec::with_capacity(MAX_COMPARISON_COMMITS.saturating_add(2));
    let tip_label = history.first().map_or_else(
        || "Tip · unborn".to_owned(),
        |commit| format!("Tip · {} · {}", short_oid(commit.id), commit.summary),
    );
    options.push(ComparisonPointOption {
        point: ComparisonPoint::BranchTip,
        label: tip_label,
    });
    options.extend(
        history
            .iter()
            .skip(1)
            .take(MAX_COMPARISON_COMMITS.saturating_sub(1))
            .map(|commit| ComparisonPointOption {
                point: ComparisonPoint::Commit(commit.id.to_string()),
                label: format!("{} · {}", short_oid(commit.id), commit.summary),
            }),
    );
    options
}

fn retain_selected_point(
    options: &mut Vec<ComparisonPointOption>,
    point: &super::ResolvedPoint,
    history: &[HistoryCommit],
) {
    if point.descriptor == ComparisonPoint::WorkingTree {
        return;
    }
    if options
        .iter()
        .any(|option| option.point == point.descriptor)
    {
        return;
    }
    let label = point.commit_id.map_or_else(
        || point.label.clone(),
        |id| {
            let summary = history
                .iter()
                .find(|commit| commit.id == id)
                .map(|commit| commit.summary.as_str())
                .unwrap_or("(no summary)");
            format!("{} · {}", short_oid(id), summary)
        },
    );
    options.push(ComparisonPointOption {
        point: point.descriptor.clone(),
        label,
    });
}
