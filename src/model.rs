use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HunkId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LineId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommentId(pub u64);

/// A repository-relative Git path with byte-exact identity and a safe display form.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RepoPath {
    raw: Vec<u8>,
    display: String,
}

impl RepoPath {
    pub fn from_git_bytes(raw: impl AsRef<[u8]>) -> Self {
        Self::from_raw(raw.as_ref().to_vec())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.raw
    }

    pub fn display(&self) -> &str {
        &self.display
    }

    fn from_raw(raw: Vec<u8>) -> Self {
        let display = escape_path(&raw);
        Self { raw, display }
    }
}

impl From<&str> for RepoPath {
    fn from(value: &str) -> Self {
        Self::from_git_bytes(value)
    }
}

impl From<String> for RepoPath {
    fn from(value: String) -> Self {
        Self::from_raw(value.into_bytes())
    }
}

fn escape_path(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(value) => escape_utf8_path(value),
        Err(_) => escape_byte_path(raw),
    }
}

fn escape_utf8_path(value: &str) -> String {
    let mut display = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' => display.push_str("\\\\"),
            '\0'..='\u{1f}' | '\u{7f}' => {
                write!(display, "\\x{:02X}", character as u32)
                    .expect("writing to a String cannot fail");
            }
            character if character.is_control() || is_bidi_control(character) => {
                write!(display, "\\u{{{:X}}}", character as u32)
                    .expect("writing to a String cannot fail");
            }
            character => display.push(character),
        }
    }
    display
}

fn is_bidi_control(character: char) -> bool {
    matches!(
        character,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

fn escape_byte_path(raw: &[u8]) -> String {
    let mut display = String::with_capacity(raw.len());
    for byte in raw {
        match *byte {
            b'\\' => display.push_str("\\\\"),
            b' '..=b'~' => display.push(char::from(*byte)),
            byte => {
                write!(display, "\\x{byte:02X}").expect("writing to a String cannot fail");
            }
        }
    }
    display
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffContent {
    Text,
    Binary {
        old_bytes: Option<u64>,
        new_bytes: Option<u64>,
        old_digest: Option<String>,
        new_digest: Option<String>,
    },
    TooLarge {
        old_bytes: Option<u64>,
        new_bytes: Option<u64>,
        limit: u64,
    },
    MetadataOnly {
        old_mode: u32,
        new_mode: u32,
    },
    Symlink {
        old_target: Option<Vec<u8>>,
        new_target: Option<Vec<u8>>,
    },
    Submodule {
        old_oid: Option<String>,
        new_oid: Option<String>,
    },
    Unsupported {
        reason: String,
    },
}

impl DiffContent {
    pub const fn is_text(&self) -> bool {
        matches!(self, Self::Text)
    }

    /// Returns a concise explanation for content that cannot be shown as line rows.
    pub fn non_text_description(&self) -> Option<String> {
        match self {
            Self::Text => None,
            Self::Binary {
                old_bytes,
                new_bytes,
                ..
            } => Some(format!(
                "Binary content (old: {}, new: {})",
                byte_count(*old_bytes),
                byte_count(*new_bytes)
            )),
            Self::TooLarge {
                old_bytes,
                new_bytes,
                limit,
            } => Some(format!(
                "Content exceeds the {limit}-byte diff limit (old: {}, new: {})",
                byte_count(*old_bytes),
                byte_count(*new_bytes)
            )),
            Self::MetadataOnly { old_mode, new_mode } => Some(format!(
                "File mode changed from {old_mode:o} to {new_mode:o}"
            )),
            Self::Symlink {
                old_target,
                new_target,
            } => Some(format!(
                "Symbolic link target changed (old: {}, new: {})",
                byte_value(old_target.as_deref()),
                byte_value(new_target.as_deref())
            )),
            Self::Submodule {
                old_oid,
                new_oid: None,
            } => Some(format!(
                "Submodule change (old: {}; working-tree commit not inspected)",
                old_oid.as_deref().unwrap_or("missing")
            )),
            Self::Submodule {
                old_oid,
                new_oid: Some(new_oid),
            } => Some(format!(
                "Submodule commit changed (old: {}, new: {new_oid})",
                old_oid.as_deref().unwrap_or("missing")
            )),
            Self::Unsupported { reason } => Some(reason.clone()),
        }
    }
}

fn byte_count(value: Option<u64>) -> String {
    value.map_or_else(|| "missing".to_owned(), |bytes| format!("{bytes} bytes"))
}

fn byte_value(value: Option<&[u8]>) -> String {
    value.map_or_else(
        || "missing".to_owned(),
        |bytes| {
            let escaped = escape_path(bytes);
            if escaped.is_empty() {
                "<empty>".to_owned()
            } else {
                escaped
            }
        },
    )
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

    pub const fn is_selectable(self) -> bool {
        !matches!(self, Self::Hunk)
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
    pub missing_newline: bool,
}

impl DiffRow {
    pub fn display_text(&self) -> Cow<'_, str> {
        if self.missing_newline {
            Cow::Owned(format!("{}  ⟵ no newline at EOF", self.text))
        } else {
            Cow::Borrowed(&self.text)
        }
    }
}

#[derive(Clone, Debug)]
pub struct DiffFile {
    pub id: FileId,
    pub old_path: Option<RepoPath>,
    pub new_path: Option<RepoPath>,
    pub status: FileStatus,
    pub content: DiffContent,
    pub old_mode: Option<u32>,
    pub new_mode: Option<u32>,
    pub language: &'static str,
    pub additions: usize,
    pub deletions: usize,
    pub rows: Vec<DiffRow>,
}

impl DiffFile {
    pub fn display_path(&self) -> &str {
        self.new_path
            .as_ref()
            .or(self.old_path.as_ref())
            .map(RepoPath::display)
            .unwrap_or("<unknown>")
    }

    pub fn mode_change(&self) -> Option<(u32, u32)> {
        self.old_mode
            .zip(self.new_mode)
            .filter(|(old, new)| old != new)
    }

    pub fn has_selectable_rows(&self) -> bool {
        self.content.is_text() && self.rows.iter().any(|row| row.kind.is_selectable())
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
    pub from_label: String,
    pub to_label: String,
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
    #[cfg(test)]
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
