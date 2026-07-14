use std::collections::BTreeMap;

use crate::model::{DiffFile, RepoPath};

use super::file_path_bytes;

#[derive(Debug)]
pub(super) enum OutlineRow<'a> {
    DirectoryGroup { path: RepoPath },
    File { file: &'a DiffFile, label: String },
}

/// Groups changed files by their immediate parent directory.
///
/// The input is already ordered by raw Git path and file ID. A `BTreeMap`
/// keeps directory groups in that same byte-oriented order while preserving
/// the deterministic order of files inside each group.
pub(super) fn build<'a>(files: Vec<&'a DiffFile>) -> Vec<OutlineRow<'a>> {
    let mut groups: BTreeMap<Vec<u8>, Vec<(&'a DiffFile, String)>> = BTreeMap::new();

    for file in files {
        let (parent, file_name) = split_path(file_path_bytes(file));
        groups
            .entry(parent.to_vec())
            .or_default()
            .push((file, display_component(file_name)));
    }

    let mut outline = Vec::new();
    for (parent, files) in groups {
        if !parent.is_empty() {
            outline.push(OutlineRow::DirectoryGroup {
                path: RepoPath::from_git_bytes(&parent),
            });
        }
        outline.extend(
            files
                .into_iter()
                .map(|(file, label)| OutlineRow::File { file, label }),
        );
    }
    outline
}

fn split_path(path: &[u8]) -> (&[u8], &[u8]) {
    path.iter()
        .rposition(|byte| *byte == b'/')
        .map_or((&[][..], path), |separator| {
            (&path[..separator], &path[separator + 1..])
        })
}

fn display_component(component: &[u8]) -> String {
    let display = RepoPath::from_git_bytes(component).display().to_owned();
    if display.is_empty() {
        "<unknown>".to_owned()
    } else {
        display
    }
}
