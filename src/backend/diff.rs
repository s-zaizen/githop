use std::io;

use gix::diff::blob::{
    Algorithm, InternedInput, UnifiedDiff, diff_with_slider_heuristics,
    sources::byte_lines,
    unified_diff::{ConsumeHunk, ContextSize, DiffLineKind, HunkHeader},
};

use crate::model::{DiffContent, DiffFile, DiffRow, FileStatus, HunkId, LineId, LineKind};

const CONTEXT_LINES: u32 = 3;
const MAX_INPUT_LINES: usize = 200_000;

#[derive(Default)]
pub(super) struct Ids {
    next_hunk: usize,
    next_line: usize,
}

#[derive(Debug)]
pub(super) struct TextDiff {
    pub rows: Vec<DiffRow>,
    pub additions: usize,
    pub deletions: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowLimitExceeded;

pub(super) fn build_rows(
    old: &[u8],
    new: &[u8],
    ids: &mut Ids,
    max_rows: usize,
) -> Result<TextDiff, RowLimitExceeded> {
    if line_count(old).saturating_add(line_count(new)) > MAX_INPUT_LINES {
        return Err(RowLimitExceeded);
    }
    // Keep terminators in the diff tokens so an EOF-newline-only change is not lost.
    // Row text is normalized for rendering when hunks are collected below.
    let input = InternedInput::new(byte_lines(old), byte_lines(new));
    let computed = diff_with_slider_heuristics(Algorithm::Histogram, &input);
    let collector = RowCollector {
        rows: Vec::new(),
        additions: 0,
        deletions: 0,
        next_hunk: ids.next_hunk,
        next_line: ids.next_line,
        max_rows,
    };

    let collected = UnifiedDiff::new(
        &computed,
        &input,
        collector,
        ContextSize::symmetrical(CONTEXT_LINES),
    )
    .consume()
    .map_err(|_| RowLimitExceeded)?;

    ids.next_hunk = collected.next_hunk;
    ids.next_line = collected.next_line;

    Ok(TextDiff {
        rows: collected.rows,
        additions: collected.additions,
        deletions: collected.deletions,
    })
}

fn line_count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|byte| **byte == b'\n').count()
        + usize::from(!bytes.is_empty() && !bytes.ends_with(b"\n"))
}

struct RowCollector {
    rows: Vec<DiffRow>,
    additions: usize,
    deletions: usize,
    next_hunk: usize,
    next_line: usize,
    max_rows: usize,
}

impl ConsumeHunk for RowCollector {
    type Out = Self;

    fn consume_hunk(
        &mut self,
        header: HunkHeader,
        lines: &[(DiffLineKind, &[u8])],
    ) -> io::Result<()> {
        let required = 1usize.saturating_add(lines.len());
        if self.rows.len().saturating_add(required) > self.max_rows {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "diff row limit exceeded",
            ));
        }

        let hunk_id = HunkId(self.next_hunk);
        self.next_hunk += 1;
        let header_line_id = self.line_id();
        self.rows.push(DiffRow {
            id: header_line_id,
            hunk_id,
            kind: LineKind::Hunk,
            old_line: None,
            new_line: None,
            text: header.to_string(),
            missing_newline: false,
        });

        let mut old_line = header.before_hunk_start;
        let mut new_line = header.after_hunk_start;
        for (kind, bytes) in lines {
            let missing_newline = !bytes.ends_with(b"\n");
            let bytes = match bytes.strip_suffix(b"\n") {
                Some(line) => line.strip_suffix(b"\r").unwrap_or(line),
                None => bytes,
            };
            let text = std::str::from_utf8(bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
                .to_owned();
            let (row_kind, row_old, row_new) = match kind {
                DiffLineKind::Context => {
                    let row = (LineKind::Context, Some(old_line), Some(new_line));
                    old_line += 1;
                    new_line += 1;
                    row
                }
                DiffLineKind::Add => {
                    self.additions += 1;
                    let row = (LineKind::Added, None, Some(new_line));
                    new_line += 1;
                    row
                }
                DiffLineKind::Remove => {
                    self.deletions += 1;
                    let row = (LineKind::Deleted, Some(old_line), None);
                    old_line += 1;
                    row
                }
            };
            let line_id = self.line_id();
            self.rows.push(DiffRow {
                id: line_id,
                hunk_id,
                kind: row_kind,
                old_line: row_old,
                new_line: row_new,
                text,
                missing_newline,
            });
        }
        Ok(())
    }

    fn finish(self) -> Self::Out {
        self
    }
}

impl RowCollector {
    fn line_id(&mut self) -> LineId {
        let id = LineId(self.next_line);
        self.next_line += 1;
        id
    }
}

pub(super) fn language_for_path(path: &[u8]) -> &'static str {
    let filename = path.rsplit(|byte| *byte == b'/').next().unwrap_or(path);
    let extension = filename
        .iter()
        .rposition(|byte| *byte == b'.')
        .map(|index| &filename[index + 1..]);

    match extension {
        Some(b"rs") => "rs",
        Some(b"c" | b"h") => "c",
        Some(b"cc" | b"cpp" | b"cxx" | b"hpp") => "cpp",
        Some(b"css") => "css",
        Some(b"go") => "go",
        Some(b"html" | b"htm") => "html",
        Some(b"java") => "java",
        Some(b"js" | b"mjs" | b"cjs") => "javascript",
        Some(b"json") => "json",
        Some(b"kt" | b"kts") => "kotlin",
        Some(b"md" | b"markdown") => "markdown",
        Some(b"py") => "python",
        Some(b"rb") => "ruby",
        Some(b"sh" | b"bash" | b"zsh") => "shell",
        Some(b"toml") => "toml",
        Some(b"ts" | b"mts" | b"cts") => "typescript",
        Some(b"tsx") => "tsx",
        Some(b"xml") => "xml",
        Some(b"yaml" | b"yml") => "yaml",
        _ => "text",
    }
}

pub(super) fn surface_digest(root: &[u8], comparison: &[u8], files: &[DiffFile]) -> String {
    let mut digest = SurfaceDigest::new();
    digest.bytes(root);
    digest.bytes(comparison);
    digest.usize(files.len());

    for file in files {
        digest.usize(file.id.0);
        digest.optional_bytes(file.old_path.as_ref().map(|path| path.as_bytes()));
        digest.optional_bytes(file.new_path.as_ref().map(|path| path.as_bytes()));
        digest.byte(match file.status {
            FileStatus::Added => 0,
            FileStatus::Modified => 1,
            FileStatus::Deleted => 2,
        });
        digest_content(&mut digest, &file.content);
        digest.optional_u64(file.old_mode.map(u64::from));
        digest.optional_u64(file.new_mode.map(u64::from));
        digest.bytes(file.language.as_bytes());
        digest.usize(file.additions);
        digest.usize(file.deletions);
        digest.usize(file.rows.len());
        for row in &file.rows {
            digest.usize(row.id.0);
            digest.usize(row.hunk_id.0);
            digest.byte(match row.kind {
                LineKind::Hunk => 0,
                LineKind::Context => 1,
                LineKind::Added => 2,
                LineKind::Deleted => 3,
            });
            digest.optional_u32(row.old_line);
            digest.optional_u32(row.new_line);
            digest.bytes(row.text.as_bytes());
            digest.byte(u8::from(row.missing_newline));
        }
    }

    format!("worktree:{}", digest.finish())
}

fn digest_content(digest: &mut SurfaceDigest, content: &DiffContent) {
    match content {
        DiffContent::Text => digest.byte(0),
        DiffContent::Binary {
            old_bytes,
            new_bytes,
            old_digest,
            new_digest,
        } => {
            digest.byte(1);
            digest.optional_u64(*old_bytes);
            digest.optional_u64(*new_bytes);
            digest.optional_bytes(old_digest.as_deref().map(str::as_bytes));
            digest.optional_bytes(new_digest.as_deref().map(str::as_bytes));
        }
        DiffContent::TooLarge {
            old_bytes,
            new_bytes,
            limit,
        } => {
            digest.byte(2);
            digest.optional_u64(*old_bytes);
            digest.optional_u64(*new_bytes);
            digest.u64(*limit);
        }
        DiffContent::MetadataOnly { old_mode, new_mode } => {
            digest.byte(3);
            digest.u64(u64::from(*old_mode));
            digest.u64(u64::from(*new_mode));
        }
        DiffContent::Symlink {
            old_target,
            new_target,
        } => {
            digest.byte(4);
            digest.optional_bytes(old_target.as_deref());
            digest.optional_bytes(new_target.as_deref());
        }
        DiffContent::Submodule { old_oid, new_oid } => {
            digest.byte(5);
            digest.optional_bytes(old_oid.as_deref().map(str::as_bytes));
            digest.optional_bytes(new_oid.as_deref().map(str::as_bytes));
        }
        DiffContent::Unsupported { reason } => {
            digest.byte(6);
            digest.bytes(reason.as_bytes());
        }
    }
}

struct SurfaceDigest(gix::hash::Hasher);

pub(super) fn content_digest(bytes: &[u8]) -> String {
    let mut digest = gix::hash::hasher(gix::hash::Kind::Sha256);
    digest.update(bytes);
    digest
        .try_finalize()
        .expect("SHA-256 finalization cannot report a SHA-1 collision")
        .to_string()
}

impl SurfaceDigest {
    fn new() -> Self {
        Self(gix::hash::hasher(gix::hash::Kind::Sha256))
    }

    fn byte(&mut self, byte: u8) {
        self.0.update(&[byte]);
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.usize(bytes.len());
        self.0.update(bytes);
    }

    fn optional_bytes(&mut self, bytes: Option<&[u8]>) {
        match bytes {
            Some(bytes) => {
                self.byte(1);
                self.bytes(bytes);
            }
            None => self.byte(0),
        }
    }

    fn optional_u32(&mut self, value: Option<u32>) {
        self.optional_u64(value.map(u64::from));
    }

    fn optional_u64(&mut self, value: Option<u64>) {
        match value {
            Some(value) => {
                self.byte(1);
                self.u64(value);
            }
            None => self.byte(0),
        }
    }

    fn usize(&mut self, value: usize) {
        self.u64(value as u64);
    }

    fn u64(&mut self, value: u64) {
        self.0.update(&value.to_le_bytes());
    }

    fn finish(self) -> gix::ObjectId {
        self.0
            .try_finalize()
            .expect("SHA-256 finalization cannot report a SHA-1 collision")
    }
}
