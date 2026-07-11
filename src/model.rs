use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HunkId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LineId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommentId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
}

impl FileStatus {
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Modified => "modified",
            Self::Deleted => "deleted",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Hunk,
    Context,
    Added,
    Deleted,
}

impl LineKind {
    pub const fn prefix(self) -> char {
        match self {
            Self::Hunk | Self::Context => ' ',
            Self::Added => '+',
            Self::Deleted => '-',
        }
    }
}

#[derive(Clone, Debug)]
pub struct DiffRow {
    pub id: LineId,
    pub hunk_id: HunkId,
    pub kind: LineKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct DiffFile {
    pub id: FileId,
    pub old_path: Option<String>,
    pub new_path: Option<String>,
    pub status: FileStatus,
    pub language: &'static str,
    pub additions: usize,
    pub deletions: usize,
    pub rows: Vec<DiffRow>,
}

impl DiffFile {
    pub fn display_path(&self) -> &str {
        self.new_path
            .as_deref()
            .or(self.old_path.as_deref())
            .unwrap_or("<unknown>")
    }

    pub fn row_index(&self, id: LineId) -> Option<usize> {
        self.rows.iter().position(|row| row.id == id)
    }

    pub fn normalized_bounds(&self, range: LineRange) -> Option<(usize, usize)> {
        if self.id != range.file_id {
            return None;
        }
        let start = self.row_index(range.start)?;
        let end = self.row_index(range.end)?;
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };

        let rows = &self.rows[start..=end];
        if rows
            .iter()
            .any(|row| row.hunk_id != range.hunk_id || row.kind == LineKind::Hunk)
        {
            return None;
        }
        Some((start, end))
    }

    pub fn line_spans(&self, range: LineRange) -> Option<LineSpans> {
        let (start, end) = self.normalized_bounds(range)?;
        let rows = &self.rows[start..=end];
        Some(LineSpans {
            old: min_max(rows.iter().filter_map(|row| row.old_line)),
            new: min_max(rows.iter().filter_map(|row| row.new_line)),
        })
    }
}

fn min_max(lines: impl Iterator<Item = u32>) -> Option<(u32, u32)> {
    lines.fold(None, |span, line| {
        Some(match span {
            Some((min, max)) => (min.min(line), max.max(line)),
            None => (line, line),
        })
    })
}

#[derive(Clone, Debug)]
pub struct DiffSnapshot {
    pub repository: String,
    pub base: String,
    pub head: String,
    pub snapshot_id: String,
    pub files: Vec<DiffFile>,
}

impl DiffSnapshot {
    pub fn file(&self, id: FileId) -> Option<&DiffFile> {
        self.files.iter().find(|file| file.id == id)
    }

    pub fn file_position(&self, id: FileId) -> Option<usize> {
        self.files.iter().position(|file| file.id == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRange {
    pub file_id: FileId,
    pub hunk_id: HunkId,
    pub start: LineId,
    pub end: LineId,
}

impl LineRange {
    pub const fn single(file_id: FileId, hunk_id: HunkId, line: LineId) -> Self {
        Self {
            file_id,
            hunk_id,
            start: line,
            end: line,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineSpans {
    pub old: Option<(u32, u32)>,
    pub new: Option<(u32, u32)>,
}

#[derive(Clone, Debug)]
pub struct ReviewComment {
    pub id: CommentId,
    pub anchor: LineRange,
    pub body: String,
}

/// A complete, presentation-independent request to save one review draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewDraft {
    New {
        anchor: LineRange,
        body: String,
    },
    Edit {
        comment_id: CommentId,
        anchor: LineRange,
        body: String,
    },
}

#[derive(Clone, Debug, Default)]
pub struct ReviewState {
    pub viewed: BTreeSet<FileId>,
    pub comments: Vec<ReviewComment>,
    next_comment_id: u64,
}

impl ReviewState {
    pub fn with_next_comment_id(next_comment_id: u64) -> Self {
        Self {
            next_comment_id,
            ..Self::default()
        }
    }

    pub fn add_comment(&mut self, anchor: LineRange, body: &str) -> Option<CommentId> {
        let body = body.trim();
        if body.is_empty() {
            return None;
        }
        let id = CommentId(self.next_comment_id.max(1));
        self.next_comment_id = id.0.checked_add(1)?;
        self.comments.push(ReviewComment {
            id,
            anchor,
            body: body.to_owned(),
        });
        Some(id)
    }

    pub fn update_comment(&mut self, id: CommentId, anchor: LineRange, body: &str) -> bool {
        let body = body.trim();
        if body.is_empty() {
            return false;
        }
        let Some(comment) = self.comments.iter_mut().find(|comment| comment.id == id) else {
            return false;
        };
        comment.anchor = anchor;
        comment.body = body.to_owned();
        true
    }

    pub fn remove_comment(&mut self, id: CommentId) {
        self.comments.retain(|comment| comment.id != id);
    }

    pub fn set_viewed(&mut self, file_id: FileId, viewed: bool) {
        if viewed {
            self.viewed.insert(file_id);
        } else {
            self.viewed.remove(&file_id);
        }
    }

    pub fn comment_count_for(&self, file_id: FileId) -> usize {
        self.comments
            .iter()
            .filter(|comment| comment.anchor.file_id == file_id)
            .count()
    }

    pub(crate) fn normalize_next_comment_id(&mut self) {
        let next_after_existing = self
            .comments
            .iter()
            .map(|comment| comment.id.0)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        self.next_comment_id = self.next_comment_id.max(next_after_existing).max(1);
    }

    pub(crate) fn can_allocate_comment_id(&self) -> bool {
        self.next_comment_id < u64::MAX
    }
}

#[cfg(test)]
mod tests;
