use std::collections::BTreeSet;

use gix::bstr::ByteSlice;

use super::{
    GitStage, RawPath, RepositoryLoadCancellation, RepositoryLoadError, check_cancelled, git_error,
};
use crate::model::RepoPath;

const MAX_BASE_REFSPECS: usize = 128;
const MAX_BASE_REFSPEC_BYTES: usize = 64 * 1024;
const MAX_BASE_REMOTES: usize = 128;
const MAX_BASE_REMOTE_BYTES: usize = 64 * 1024;
const MAX_REF_NAME_BYTES: usize = 4 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Comparison {
    base_tree_id: gix::ObjectId,
    merge_base_id: Option<gix::ObjectId>,
    head_commit_id: Option<gix::ObjectId>,
    target_commit_id: Option<gix::ObjectId>,
    target_ref: Option<RawPath>,
    head_ref: Option<RawPath>,
    base_label: String,
    head_label: String,
}

#[derive(Clone, Debug)]
struct ConfiguredBase {
    tracking_ref: RawPath,
    remote: Option<RawPath>,
    tracks_current_branch: bool,
}

impl Comparison {
    pub(super) fn resolve(
        repo: &gix::Repository,
        cancellation: &RepositoryLoadCancellation,
    ) -> Result<Self, RepositoryLoadError> {
        check_cancelled(cancellation)?;
        let mut head = repo
            .head()
            .map_err(|error| git_error(GitStage::Revision, "could not read HEAD", error))?;
        let head_ref = head.referent_name().map(|name| name.as_bstr().to_vec());
        let head_name = head_ref
            .as_deref()
            .map(short_ref_label)
            .unwrap_or_else(|| "detached HEAD".to_owned());

        if head.is_unborn() {
            return Ok(Self {
                base_tree_id: repo.empty_tree().id,
                merge_base_id: None,
                head_commit_id: None,
                target_commit_id: None,
                target_ref: None,
                head_ref,
                base_label: "Empty tree".to_owned(),
                head_label: format!("{head_name} (unborn) + Working Tree"),
            });
        }

        let head_commit = head.peel_to_commit().map_err(|error| {
            git_error(GitStage::Revision, "could not resolve HEAD commit", error)
        })?;
        let head_commit_id = head_commit.id().detach();
        let head_tree_id = head_commit
            .tree_id()
            .map_err(|error| git_error(GitStage::Revision, "could not resolve HEAD tree", error))?
            .detach();

        if let Some((target_ref, target_commit_id, merge_base_id)) =
            resolve_target_base(repo, head_ref.as_deref(), head_commit_id, cancellation)?
        {
            let base_tree_id = repo
                .find_commit(merge_base_id)
                .map_err(|error| {
                    git_error(
                        GitStage::Revision,
                        "could not load the merge-base commit",
                        error,
                    )
                })?
                .tree_id()
                .map_err(|error| {
                    git_error(
                        GitStage::Revision,
                        "could not resolve the merge-base tree",
                        error,
                    )
                })?
                .detach();
            return Ok(Self {
                base_tree_id,
                merge_base_id: Some(merge_base_id),
                head_commit_id: Some(head_commit_id),
                target_commit_id: Some(target_commit_id),
                base_label: format!(
                    "{} · merge-base {}",
                    short_ref_label(&target_ref),
                    short_oid(merge_base_id)
                ),
                head_label: format!("{head_name} @ {} + Working Tree", short_oid(head_commit_id)),
                target_ref: Some(target_ref),
                head_ref,
            });
        }

        Ok(Self {
            base_tree_id: head_tree_id,
            merge_base_id: Some(head_commit_id),
            head_commit_id: Some(head_commit_id),
            target_commit_id: None,
            target_ref: None,
            head_ref,
            base_label: format!("{head_name} @ {}", short_oid(head_commit_id)),
            head_label: "Working Tree".to_owned(),
        })
    }

    pub(super) fn base_tree_id(&self) -> gix::ObjectId {
        self.base_tree_id
    }

    pub(super) fn base_label(&self) -> &str {
        &self.base_label
    }

    pub(super) fn head_label(&self) -> &str {
        &self.head_label
    }

    pub(super) fn identity(&self) -> Vec<u8> {
        fn bytes(output: &mut Vec<u8>, value: &[u8]) {
            output.extend_from_slice(&(value.len() as u64).to_le_bytes());
            output.extend_from_slice(value);
        }

        fn optional_bytes(output: &mut Vec<u8>, value: Option<&[u8]>) {
            match value {
                Some(value) => {
                    output.push(1);
                    bytes(output, value);
                }
                None => output.push(0),
            }
        }

        let mut output = Vec::with_capacity(256);
        bytes(&mut output, b"githop-comparison-v1");
        bytes(&mut output, self.base_tree_id.as_bytes());
        optional_bytes(
            &mut output,
            self.merge_base_id
                .as_ref()
                .map(|id| AsRef::<gix::hash::oid>::as_ref(id).as_bytes()),
        );
        optional_bytes(
            &mut output,
            self.head_commit_id
                .as_ref()
                .map(|id| AsRef::<gix::hash::oid>::as_ref(id).as_bytes()),
        );
        optional_bytes(
            &mut output,
            self.target_commit_id
                .as_ref()
                .map(|id| AsRef::<gix::hash::oid>::as_ref(id).as_bytes()),
        );
        optional_bytes(&mut output, self.target_ref.as_deref());
        optional_bytes(&mut output, self.head_ref.as_deref());
        output
    }
}

fn resolve_target_base(
    repo: &gix::Repository,
    head_ref: Option<&[u8]>,
    head_commit_id: gix::ObjectId,
    cancellation: &RepositoryLoadCancellation,
) -> Result<Option<(RawPath, gix::ObjectId, gix::ObjectId)>, RepositoryLoadError> {
    let configured = head_ref
        .map(|head_ref| configured_base(repo, head_ref))
        .transpose()?
        .flatten();
    let deferred_tracking_ref = configured
        .as_ref()
        .filter(|configured| configured.tracks_current_branch)
        .map(|configured| configured.tracking_ref.clone());
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::new();
    {
        let mut push = |candidate: RawPath| {
            if deferred_tracking_ref.as_deref() != Some(candidate.as_slice())
                && seen.insert(candidate.clone())
            {
                candidates.push(candidate);
            }
        };

        if let Some(configured) = configured
            .as_ref()
            .filter(|configured| !configured.tracks_current_branch)
        {
            push(configured.tracking_ref.clone());
        }

        let mut remotes = Vec::new();
        if let Some(remote) = configured
            .as_ref()
            .and_then(|configured| configured.remote.clone())
        {
            remotes.push(remote);
        }
        if !remotes.iter().any(|remote| remote == b"origin") {
            remotes.push(b"origin".to_vec());
        }
        let configured_remotes = configured_remote_names(repo)?;
        let default_remote = if configured_remotes.len() == 1 {
            configured_remotes.into_iter().next()
        } else if configured_remotes.contains(b"origin".as_slice()) {
            Some(b"origin".to_vec())
        } else {
            None
        };
        if let Some(remote) = default_remote
            && !remotes.contains(&remote)
        {
            remotes.push(remote);
        }
        for remote in &remotes {
            push(remote_ref(remote, b"HEAD"));
        }
        for branch in [b"main".as_slice(), b"master", b"develop"] {
            for remote in &remotes {
                push(remote_ref(remote, branch));
            }
        }
        for branch in [b"main".as_slice(), b"master", b"develop"] {
            let mut candidate = b"refs/heads/".to_vec();
            candidate.extend_from_slice(branch);
            push(candidate);
        }
    }
    if let Some(candidate) = deferred_tracking_ref
        && seen.insert(candidate.clone())
    {
        candidates.push(candidate);
    }

    for candidate in candidates {
        check_cancelled(cancellation)?;
        if head_ref == Some(candidate.as_slice()) {
            continue;
        }
        let Some(mut reference) =
            repo.try_find_reference(candidate.as_bstr())
                .map_err(|error| {
                    git_error(
                        GitStage::Revision,
                        "could not inspect an automatic base reference",
                        error,
                    )
                })?
        else {
            continue;
        };
        let target_commit = match reference.peel_to_commit() {
            Ok(commit) => commit,
            Err(_) => continue,
        };
        let target_commit_id = target_commit.id().detach();
        let merge_base = repo.merge_base(target_commit_id, head_commit_id);
        check_cancelled(cancellation)?;
        let merge_base_id = match merge_base {
            Ok(id) => id.detach(),
            Err(gix::repository::merge_base::Error::NotFound { .. }) => continue,
            Err(error) => {
                return Err(git_error(
                    GitStage::Revision,
                    "could not calculate the automatic merge base",
                    error,
                ));
            }
        };
        return Ok(Some((candidate, target_commit_id, merge_base_id)));
    }
    Ok(None)
}

fn configured_base(
    repo: &gix::Repository,
    head_ref: &[u8],
) -> Result<Option<ConfiguredBase>, RepositoryLoadError> {
    let Some(branch) = head_ref.strip_prefix(b"refs/heads/") else {
        return Ok(None);
    };
    if branch.len() > MAX_REF_NAME_BYTES {
        return Err(revision_error(
            "current branch name exceeds the safety limit",
        ));
    }
    let config = repo.config_snapshot();
    let Some(remote) = config.string_by("branch", Some(branch.as_bstr()), "remote") else {
        return Ok(None);
    };
    let Some(merge) = config.string_by("branch", Some(branch.as_bstr()), "merge") else {
        return Ok(None);
    };
    if remote.len() > MAX_REF_NAME_BYTES || merge.len() > MAX_REF_NAME_BYTES {
        return Err(revision_error(
            "configured upstream name exceeds the safety limit",
        ));
    }
    let Some(merge_branch) = merge.strip_prefix(b"refs/heads/") else {
        return Err(revision_error(
            "configured upstream is not a local branch reference",
        ));
    };
    let tracks_current_branch = merge_branch == branch;

    if remote.as_ref() == b"." {
        let tracking_ref = gix::refs::FullName::try_from(merge.into_owned())
            .map_err(|error| {
                git_error(
                    GitStage::Revision,
                    "configured local upstream is not a valid reference",
                    error,
                )
            })?
            .as_bstr()
            .to_vec();
        return Ok(Some(ConfiguredBase {
            tracking_ref,
            remote: None,
            tracks_current_branch,
        }));
    }
    let remote = gix::remote::name::validated(remote.into_owned()).map_err(|error| {
        git_error(
            GitStage::Revision,
            "configured upstream remote name is invalid",
            error,
        )
    })?;
    let Some(fetch_specs) = config.strings_by("remote", Some(remote.as_bstr()), "fetch") else {
        return Ok(None);
    };
    if fetch_specs.len() > MAX_BASE_REFSPECS
        || fetch_specs.iter().map(|spec| spec.len()).sum::<usize>() > MAX_BASE_REFSPEC_BYTES
        || fetch_specs
            .iter()
            .any(|spec| spec.len() > MAX_REF_NAME_BYTES)
    {
        return Err(revision_error(
            "configured fetch refspecs exceed the safety limit",
        ));
    }
    let specs = fetch_specs
        .iter()
        .map(|spec| {
            gix::refspec::parse(spec.as_ref(), gix::refspec::parse::Operation::Fetch).map_err(
                |error| {
                    git_error(
                        GitStage::Revision,
                        "configured fetch refspec is invalid",
                        error,
                    )
                },
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    let null = repo.object_hash().null();
    let mappings = gix::refspec::MatchGroup::from_fetch_specs(specs)
        .match_lhs(
            Some(gix::refspec::match_group::Item {
                full_ref_name: merge.as_ref(),
                target: &null,
                object: None,
            })
            .into_iter(),
        )
        .mappings;
    let tracking_refs = mappings
        .into_iter()
        .filter(|mapping| mapping.item_index == Some(0))
        .filter_map(|mapping| mapping.rhs)
        .map(|name| {
            gix::refs::FullName::try_from(name.into_owned())
                .map(|name| name.as_bstr().to_vec())
                .map_err(|error| {
                    git_error(
                        GitStage::Revision,
                        "mapped upstream is not a valid reference",
                        error,
                    )
                })
        })
        .collect::<Result<BTreeSet<_>, _>>()?;
    let mut tracking_refs = tracking_refs.into_iter();
    let Some(tracking_ref) = tracking_refs.next() else {
        return Ok(None);
    };
    if tracking_refs.next().is_some() {
        return Err(revision_error(
            "configured upstream maps to multiple tracking references",
        ));
    }
    Ok(Some(ConfiguredBase {
        tracking_ref,
        remote: Some(remote.into()),
        tracks_current_branch,
    }))
}

fn configured_remote_names(
    repo: &gix::Repository,
) -> Result<BTreeSet<RawPath>, RepositoryLoadError> {
    let config = repo.config_snapshot();
    let Some(sections) = config.sections_by_name("remote") else {
        return Ok(BTreeSet::new());
    };
    let mut names = BTreeSet::new();
    let mut count = 0_usize;
    let mut bytes = 0_usize;
    for section in sections {
        count += 1;
        if count > MAX_BASE_REMOTES {
            return Err(revision_error(
                "configured remote names exceed the safety limit",
            ));
        }
        let Some(name) = section.header().subsection_name() else {
            continue;
        };
        bytes = bytes.saturating_add(name.len());
        if bytes > MAX_BASE_REMOTE_BYTES || name.len() > MAX_REF_NAME_BYTES {
            return Err(revision_error(
                "configured remote names exceed the safety limit",
            ));
        }
        if let Ok(name) = gix::remote::name::validated(name.to_owned()) {
            names.insert(name.into());
        }
    }
    Ok(names)
}

fn remote_ref(remote: &[u8], branch: &[u8]) -> RawPath {
    let mut reference = Vec::with_capacity(b"refs/remotes//".len() + remote.len() + branch.len());
    reference.extend_from_slice(b"refs/remotes/");
    reference.extend_from_slice(remote);
    reference.push(b'/');
    reference.extend_from_slice(branch);
    reference
}

fn short_ref_label(reference: &[u8]) -> String {
    let short = reference
        .strip_prefix(b"refs/heads/")
        .or_else(|| reference.strip_prefix(b"refs/remotes/"))
        .unwrap_or(reference);
    RepoPath::from_git_bytes(short).display().to_owned()
}

fn short_oid(id: gix::ObjectId) -> String {
    id.to_string().chars().take(8).collect()
}

fn revision_error(message: impl Into<String>) -> RepositoryLoadError {
    RepositoryLoadError::Git {
        stage: GitStage::Revision,
        message: message.into(),
    }
}
