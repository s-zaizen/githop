# githop PoC

`githop` is a lightweight, local-first Rust desktop client for reviewing a Git
worktree and turning line comments into a self-contained Markdown prompt for an
AI.

## Included

- Native `iced` UI with an asynchronous system folder picker
- Safe repository discovery when a repository root or one of its child folders is selected
- Read-only `gix` PR-style comparison from an automatic merge base to the final worktree state
- Staged, unstaged, deleted, and non-ignored untracked changes composed into one snapshot
- Changed files grouped by immediate parent path, with deterministic ordering, search, and viewed-file filtering
- Unified text diffs with full-width, multi-line drag selection and virtualized rendering
- Saved line comments, edit/delete/jump actions, viewed-file progress, and deterministic AI Prompt export
- Explicit preview-only states for binary, oversized, mode-only, symlink, submodule, and unsupported changes
- Empty, loading, confirmation, cancellation, retry, and persistent error states
- Generation checks for stale async results and Canvas events
- Fixed snapshot indication after the app regains focus; use **Reload** to capture current repository state

Rename similarity is deliberately not inferred in this first backend. A rename
is displayed deterministically as one deleted path and one added path.

## Run

```sh
cargo run --release
```

Choose **Open Repository**, then select a Git worktree or a folder inside one.
Click any selectable diff line for one line, or drag vertically from anywhere
on the code row to select a range. Selecting a new range replaces the current
draft; saved comments remain intact. `Escape` and **Cancel** discard only the
active draft. Use `Shift` + wheel for horizontal scrolling.

Changed Files groups each file under one full immediate-parent path. For
example, `sample/ui/src/views/settings/profile/page.rs` appears under the single
group `sample/ui/src/views/settings/profile`, not as one row per directory
component. Root files remain ungrouped. Added, deleted, and modified states
remain visible as row badges without splitting the list into categories.
**Hide viewed** removes completed files and reports how many files the active
search and viewed filter hide. **Next unviewed** follows the visible grouped
path order.

Reloading or opening another repository never silently carries line anchors
into a new snapshot. A dirty draft blocks the operation, and saved comments or
viewed state require confirmation before they are cleared.

## Comparison and safety boundary

- The comparison is `merge-base(target, HEAD) → final worktree`, so committed branch
  changes and staged, unstaged, deleted, and non-ignored untracked changes appear together.
- The target is selected from local refs only: a configured upstream that differs from
  the current branch, then the remote default branch, then conventional
  `main`/`master`/`develop` refs. A same-name upstream is considered last.
- If no usable target ref or merge base exists, the comparison falls back to
  `HEAD → final worktree`.
- Repository refs, index, and worktree are never written.
- Network fetches, credentials, telemetry, Git hooks, and nested-submodule traversal are not used.
- Reviewed repository metadata, source excerpts, and comments are not persisted by githop;
  Markdown leaves the application only through an explicit user copy action.
- Repository-configured clean/process filters and external diff drivers are disabled.
- Safe built-in Git normalization, such as CRLF handling, is still applied.
- Tracked paths below a worktree symlink are not followed; type changes stay preview-only.
- Git paths retain byte-exact identity; non-UTF-8 bytes are escaped only for display.
- A changing repository is rejected rather than returning a knowingly mixed snapshot; retry after it settles.

The PoC bounds repository processing to 20,000 changed paths, 10,000 rendered
files, 4 MiB per source, 64 MiB total source data, 100,000 rendered rows per
file, 250,000 rows overall, and 200,000 input lines per text comparison. Content
outside these limits is shown as preview-only instead of being loaded into the
diff canvas.

Submodule worktrees are not opened in this version. A staged gitlink change is
shown as preview-only, while changes made only inside a submodule require a
future submodule-aware backend.

## Typography and licenses

Diffs, repository paths, line anchors, and AI Prompt previews use the bundled
JetBrains Mono NL 2.304 Regular font. The NL variant keeps source operators
literal instead of applying programming ligatures. Prose controls retain the
default sans-serif UI font, with the existing platform CJK fallback for Japanese
text.

JetBrains Mono is distributed under the SIL Open Font License 1.1 and may be
bundled in commercial and non-commercial applications. The unmodified font,
its complete license, source version, and checksum are recorded in
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Application packaging must
ship that notice and `assets/fonts/jetbrains-mono/OFL.txt` with the binary.

## Architecture

The application uses Rust responsibility objects and explicit state machines:

- `ReviewSession` owns the immutable snapshot and saved review transitions.
- `DraftEditor` owns the idle/new/editing draft lifecycle.
- `RepositoryLoad` owns folder-pick, confirmation, loading, cancellation, retry, and failure states.
- The `backend` modules own safe repository discovery, status planning, bounded content loading, and diff projection.
- `DiffPaneState` owns metrics, scrolling, focus, and drag cancellation state.
- `diff_view` owns transient Canvas pointer capture and virtualized painting.
- `typography` owns the embedded code font and its stable iced family handle.
- `MarkdownExporter` owns deterministic Markdown projection.
- `GithopApp` remains the iced message and cross-object effect composition root.

Unit-test bodies live in module-adjacent child files such as
`src/model/tests.rs`; production files contain only `#[cfg(test)] mod tests;`.
The repository-root `tests/` directory is reserved for future black-box tests of
a public library or executable boundary.

See [`AGENTS.md`](AGENTS.md) for dependency direction, invariants, validation
gates, and commit granularity.

## Validate

```sh
git diff --check
cargo fmt --check
cargo test --all-targets --all-features
cargo clippy --all-targets --all-features -- -D warnings
cargo build --release
```

## Deferred

- Persisting and restoring review sessions
- Re-anchoring comments across changed snapshots
- Exact/fuzzy rename presentation
- Submodule worktree inspection
- Split diffs and GitHub synchronization
