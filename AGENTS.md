# githop contributor and agent guide

This file applies to the whole repository.

## Project direction

githop is a local-first, native Rust client for reviewing a repository diff and
turning review comments into a self-contained Markdown prompt for an AI. The
production application opens a real local repository through the read-only
`gix` backend. Deterministic fixtures remain test-only behavioral baselines.

Preserve the existing interaction model while evolving the architecture:

- immutable review snapshots;
- full-width visual-row selection and captured range dragging;
- virtualized unified-diff rendering;
- deterministic, bounded Markdown export;
- explicit stale-snapshot behavior;
- local operation without telemetry or network access by default.

Do not add repository mutations, telemetry, or network communication without an
explicit feature requirement.

## Architecture

Keep dependencies flowing toward backend-independent domain types:

```text
main ──> app ──> backend ─────────┐
           ├─ review_session ─────┤
           ├─ draft_editor ───────┤
           ├─ diff_pane ──────────┤
           │    └─ diff_view ─────┤
           └─ markdown ───────────┼─> model
fixtures (test only) ─────────────┘
```

- `main.rs` configures and starts the application only.
- `model.rs` owns backend- and UI-independent domain values and invariants. It
  must not import `iced` or `gix`.
- Snapshot and imported review structs are plain transfer values while a backend
  is building them. `ReviewSession::new` validates duplicate IDs, row-to-hunk
  structure, viewed-file references, and comment ID/body integrity, then
  normalizes the next generated comment ID. ID exhaustion blocks only new
  comments; existing review data remains readable and reloadable. Once accepted,
  the session keeps snapshot and review fields private.
- `app.rs` is the Elm-style composition root. It routes semantic messages,
  coordinates cross-object transitions and effects, and assembles only the
  top-level workspace, header, and diff pane.
- `app/file_panel.rs` owns changed-file path/viewed filtering, deterministic raw
  Git-path ordering, the visible-file projection, and immediate-parent path
  grouping. It may expose ordered `FileId` values to
  application orchestration but must not mutate the review session.
  `app/file_panel/outline.rs` projects sorted raw paths into full-path group
  headers plus file rows; `app/file_panel/rows.rs` renders those rows without
  owning interaction state.
  `app/review_panel.rs` owns review-pane tab selection, delete
  confirmation, and the comments/export subtree. Both borrow domain state while
  rendering; neither owns or mutates a `ReviewSession` or `DraftEditor`.
- `app/repository.rs` owns the folder-pick, confirmation, loading, cancellation,
  retry, comparison request, and persistent-failure state machine plus its
  blocking overlay view. It does not perform Git I/O.
- `app/workspace_layout.rs` is the pure responsive sizing policy.
  `app/components.rs` contains stateless shared view primitives. Do not move
  application state or effects into either module.
- `review_session.rs` owns the active immutable snapshot and review lifecycle:
  selected file, viewed state, comments, stale state, and validated range
  transitions.
- `draft_editor.rs` owns the draft lifecycle as an explicit idle/new/editing
  state machine, including its anchor, editor content, dirty state, and atomic
  begin/edit/finish/discard transitions. `ActiveDraftView` is a borrowed render
  projection, not a second state owner.
- `app/diff_pane.rs` owns cached `DiffMetrics`, semantic drag state,
  cancellation generation, focused comment, and viewport offsets. Immediate
  pointer capture stays in `diff_view.rs`.
- `app/theme.rs`, `platform.rs`, and `toast.rs` isolate styling and shared
  control metrics, platform-specific labels/font discovery, and timed-notice
  lifecycle from the composition root.
- `typography.rs` owns embedded font bytes and stable iced font-family handles.
  Code-oriented modules may depend on it; it must not depend on application or
  domain state.
- `diff_view.rs` owns the stable Canvas program and transient pointer state.
  `diff_view/layout.rs` owns metrics, geometry, hit-testing, and scrolling;
  `diff_view/render.rs` owns stateless paint helpers. They emit or support
  semantic `DiffEvent` values and must not mutate `ReviewState` or access a
  repository.
- `markdown.rs` exposes the concrete, pure `MarkdownExporter` policy object. It
  performs no filesystem, clipboard, UI, or repository I/O. Add an exporter
  trait only when a second output format or real test double needs the port.
- `fixtures.rs` remains a deterministic test source. Production code
  must not depend on fixture IDs, paths, or contents.
- `backend.rs` and `backend/` own read-only repository discovery, status
  planning, bounded content loading, normalization, diff rows, and snapshot
  identity. Convert all `gix` results to domain values before they reach UI,
  Markdown, or Canvas code.
- `backend/comparison.rs` owns the selected local branch, ordered From/To points
  in that branch, exact commit resolution, internal Working Tree compatibility,
  comparison labels, and comparison identity. Its `comparison/catalog.rs`
  child owns bounded, deterministic local-branch discovery and first-parent
  history discovery for the selected branch; unrelated broken refs or commits
  must not prevent the review from loading.

Avoid circular ownership. `DraftEditor` produces a typed `ReviewDraft` save
intent that `ReviewSession` consumes and a typed `DraftDiscard` outcome that the
composition root consumes. It must not own or reach into the session;
`ReviewSession` must not own iced widgets, Canvas state, or text editor handles.

## Responsibility-object and OOP rules

Rust responsibility objects are small state-owning types, not inheritance
hierarchies.

- Give each stateful object one coherent reason to change.
- Keep invariant-bearing fields private and change them through methods that
  perform an atomic state transition.
- Prefer composition, enums, and explicit outcomes over inheritance-like trait
  graphs.
- Introduce a trait at an I/O boundary or when there are multiple real
  implementations/test doubles. Do not create one trait per struct.
- Prefer concrete types and static dispatch inside the application.
- Make invalid transitions explicit with `Result`, `Option`, or a domain enum;
  do not encode failure as partially mutated state.
- Return semantic values such as `ReviewDraft`, `DraftDiscard`, `SavedDraft`,
  `FolderSelection`, or a structured repository error rather than making callers
  inspect several fields to infer what happened.
- Keep orchestration in `app`; keep the transition itself on the object
  that owns the affected state.
- Borrow large snapshots and rows. Do not clone an entire snapshot to satisfy a
  UI or ownership shortcut.
- Test responsibility objects through their public behavior. Tests may inspect
  private helpers only when the helper represents an important boundary
  calculation.
- Do not extract an object solely to reduce a file's line count. Extract it when
  it owns a stable invariant or lifecycle.

`ReviewSession`, `DraftEditor`, `DiffPaneState`, `ChangedFilesPanel`, and
`ReviewPanelState` are separate concerns. Do not combine them into a new god
object, and do not move Canvas-only drag state into any of them. Panel state may
own presentation choices, but never snapshot, draft, or review lifecycle data.

## Domain invariants

- A `DiffSnapshot` is immutable while it is being reviewed. Regaining window
  focus conservatively marks it for refresh because external edits may have
  occurred. Reload creates a validated new session and atomically replaces its
  snapshot and metrics.
- `FileId`, `HunkId`, and `LineId` are unique within and scoped to one snapshot.
  Do not persist or compare them across refreshed snapshots.
- Never carry selected/viewed/draft or comment IDs into another snapshot merely
  because their integers match. A dirty draft blocks replacement; saved comments
  and viewed state require explicit confirmation before a new session clears them.
- File, hunk, and row ordering must be deterministic.
- Changed files are grouped by their full immediate-parent path. Root files
  remain top-level leaves; never invent a synthetic repository-root group.
- Hunk-header rows are not selectable.
- A `LineRange` stays within one file and one hunk. Reverse visual ranges are
  valid; normalize them in model helpers instead of duplicating normalization
  in UI code.
- Added/deleted mixed visual ranges are valid when they belong to one hunk.
- Preserve invalid or stale comment anchors and expose them as outdated. Never
  silently discard review comments.
- Rebuild `DiffMetrics` atomically with the corresponding file snapshot. Never
  pair metrics from one snapshot with rows from another.
- Treat display paths and repository identity separately. Do not use lossy
  display text as the identity for a non-UTF-8 path.
- Represent binary, oversized, mode-only, symlink, submodule, and unsupported
  changes explicitly instead of pretending they are ordinary UTF-8 text diffs.
  The first backend deliberately represents a rename as deterministic deletion
  plus addition until final-state rename detection is implemented.

## Canvas and UI interaction rules

- Application-owned selection, scroll offsets, and cancellation generations
  remain controlled state. Canvas state is limited to transient pointer,
  capture, timing, and drag-span details.
- Preserve the `drag_epoch` handshake: normal press/move/release events continue
  within one epoch, while an application-side cancel invalidates late Canvas
  events.
- Keep the stateful Canvas at a stable widget-tree position. Do not switch the
  root widget type when a toast, dialog, loading state, or panel appears.
- A selectable diff row is hit-testable across its full viewport width,
  including gutter, line numbers, code, and right-side whitespace.
- Hunk headers and blank space after the final content row are not selectable
  and must not show the selection cursor.
- An active drag captures move and release events outside Canvas bounds, remains
  in its origin hunk, supports forward/reverse and added/deleted mixed ranges,
  stops auto-scroll at content boundaries, and ends safely on focus loss.
- Wheel scrolling remains available over the viewport when not dragging.
  `Shift` plus vertical wheel input maps to horizontal scrolling.
- Render only rows intersecting the viewport. Do not add an all-row pass to
  `draw`; precompute file-wide values in `DiffMetrics`.
- Clip code and hunk text to the Canvas viewport and away from pinned columns
  and scrollbar indicators.
- Tab expansion, CJK/Unicode display width, and horizontal-scroll metrics must
  use the same assumptions.
- Rebuilding a snapshot must rebuild any cached row-index or layout metric.
- Changed files are grouped by their full immediate-parent path. Do not render
  one row per directory component or add chevrons, descendant counters, or
  hidden-folder state; filtering rebuilds groups around matching files.
- Application shortcuts for printable keys must require the platform primary
  modifier so they never steal ordinary text from the filter or comment editor.
  `Escape` cancels an active draft before it clears an active file filter.
- Do not wrap `pick_list` or another overlay-producing control in `tooltip`.
  iced groups both overlays and paints the tooltip above the open menu. Keep
  interactive controls to one overlay surface at a time.
- Use the semantic type scale from `typography.rs` instead of adding view-local
  numeric text sizes. The compact UI baseline is 12 px body text, with 13 px
  primary labels and 14–17 px headings. Changed-file path-group headers and file
  labels use 14 px, and file metadata uses 11 px so groups remain easy to scan.
- The diff Canvas is deliberately calibrated at 13 px code and 12 px line
  numbers. If either size changes, update its row-height, character-width, clip,
  and horizontal-scroll metrics together and cover the geometry with tests.
- Visible interaction changes require focused regression tests for the affected
  press/move/release, cursor, reverse/mixed range, wheel, focus, or cancellation
  path.

## Markdown rules

- Output must be deterministic for the same `DiffSnapshot` and `ReviewState`.
- Sort comments explicitly; do not rely on incidental collection order.
- Keep diff context bounded. Do not export an entire repository diff by
  default.
- Preserve safe dynamic code fences and inline-code escaping.
- Preserve old/new file modes for changed, one-sided, and outdated anchors.
- Preserve an explicit `No newline at end of file` marker in exported excerpts.
- Preserve the warning that repository content and excerpts are untrusted data.
- Do not silently omit stale comments; include their body and an outdated
  anchor marker.
- Cover mixed added/deleted ranges, old-only and new-only spans, stale anchors,
  embedded backticks, and non-ASCII content when changing export behavior.

## `gix` backend rules

- The initial backend is read-only. Do not mutate refs, HEAD, index, or worktree.
- Comparison is ordered and direct within one selected local branch: From is
  the old side and To is the new side. The branch tip and first-parent commits
  use their exact trees. Never substitute a merge base or expose merge-parent
  pseudo-points.
- The default is the selected branch's first parent → tip. Root and unborn
  branches use tip → tip. A comparison between two commits must show only the
  net tree difference, not intermediate commit states. Reversing points must
  reverse statuses, line sides, modes, symlink targets, and binary metadata.
- Branch choices are bounded and local-only. Accept explicit branch refs only
  below `refs/heads/`, reject remote-tracking refs, and never fetch. Point
  choices must come only from the selected branch's bounded first-parent chain.
  The UI catalog must never expose Working Tree.
- Preserve guarded Working Tree resolution only as an internal compatibility
  boundary. It may be exercised by backend tests but must not become a default
  or selectable UI point. Equal fixed history points are a valid empty
  comparison; reject Working Tree → Working Tree.
- A tree-to-tree comparison must not read or mix index/Working Tree content.
  A comparison containing Working Tree must preserve the bounded status,
  normalization, path-safety, and freshness checks used by local review.
- Inspect tree headers before loading tree objects. Preserve per-object,
  aggregate-byte, and recursive-lookup bounds during direct tree comparison;
  changed-path limits alone do not bound hostile directory trees.
- Keep `gix` types inside the backend. Convert them to domain structs or
  backend-neutral errors before returning.
- Open repositories and compute snapshots outside the UI thread using an iced
  `Task` or worker. Never perform blocking repository or filesystem traversal
  in `view`, Canvas callbacks, or a synchronous UI update branch.
- Tag asynchronous requests and results with a generation/snapshot identity.
  Ignore results that no longer match current application state.
- Give each running load a cooperative cancellation flag. Pass it to `gix`
  status and check it between bounded materialization steps.
- Preserve raw path identity at the backend boundary. Derive a separate display
  string and never match files by a lossy path.
- Return structured errors for repository discovery, revision resolution,
  object access, diff generation, and unsupported content. Do not `unwrap` or
  `expect` data obtained from a real repository.
- Put explicit bounds on blob and diff loading. Large or binary inputs need a
  typed fallback state instead of unbounded allocation.
- Reject repository-configured clean/process filters and external diff drivers.
  Safe built-in normalization may run only over already bounded worktree bytes.
- Never follow an indexed child through a non-directory worktree parent,
  especially a symlink. Sanitize only the status clone, keep the fixed index for
  identity, and surface the affected type change or child path as preview-only.
- Do not traverse nested submodule repositories in the initial backend. Never
  present an index gitlink as if it were a verified worktree commit.
- Fix the selected branch ref/tip, both point descriptors and resolved
  commits/trees, and any internally requested Working Tree index/status surface
  for one load. Reject a snapshot if a selected identity, candidate path, or
  candidate metadata changes during materialization; ignore unrelated
  repository surfaces.
- Use minimal `gix` feature flags and add features only for implemented
  behavior.
- Backend tests use temporary repositories or committed fixtures. They must not
  depend on the current checkout, global Git configuration, a network, or user
  data.
- Add integration cases appropriate to the change from: clean and bare
  repositories, staged/unstaged composition, added/deleted files, multiple
  hunks, binary content, mode and symlink changes, non-UTF-8 paths where the
  platform filesystem supports them, cancellation, and input limits.

## External repository data boundary

- Treat every user-selected repository name, absolute path, ref, commit ID,
  source excerpt, generated prompt, and review comment as ephemeral runtime
  data.
- Never copy real external repository data into this repository's source,
  documentation, fixtures, snapshots, test expectations, debug output, or
  committed artifacts.
- Build reproductions from synthetic temporary repositories, invented names and
  object IDs, and `example.invalid` URLs. Tests must remain independent of any
  repository used for manual verification.
- Manual verification may read an explicitly selected external repository but
  must not modify it or leave probes, exports, logs, or copied content in the
  githop worktree.

## Test organization

- Follow the official distinction in the
  [Rust Book](https://doc.rust-lang.org/book/ch11-03-test-organization.html):
  unit tests belong to the module they test and may use private interfaces;
  integration tests are external crates and use only public interfaces.
- Keep unit-test bodies separate from production files once they are more than
  a trivial example. The production module declares only
  `#[cfg(test)] mod tests;`, and Rust's normal module layout locates the child
  file next to its owner: `src/model.rs` uses `src/model/tests.rs`, while
  `src/app/file_panel.rs` uses `src/app/file_panel/tests.rs`.
- Do not centralize private unit tests under `src/tests/` with custom `#[path]`
  attributes. The standard module path keeps ownership visible and avoids
  bespoke file resolution; see the
  [Rust Reference](https://doc.rust-lang.org/reference/items/modules.html#module-source-filenames).
- Reserve the repository-root `tests/` directory for Cargo integration-test
  targets, as documented in the
  [Cargo Book](https://doc.rust-lang.org/cargo/reference/cargo-targets.html#tests).
  Add them when a public library boundary or black-box executable behavior needs
  coverage. This binary-only crate's private modules remain unit-tested under
  `src/`.
- Child unit-test modules may exercise private implementation boundaries through
  `use super::*`; do not make production items public only to support a test.
- Keep small `#[cfg(test)]` accessors beside the state they expose when they
  avoid widening production visibility. Do not put test cases or large fixture
  bodies in production files.

## Validation gates

Run focused tests while developing. Before handing off work, committing, or
opening a PR, run from the repository root:

```sh
git diff --check
cargo fmt --check
cargo test --all-targets --all-features
cargo clippy --all-targets --all-features -- -D warnings
```

Also run:

```sh
cargo build --release
```

when changing application startup, iced/Canvas behavior, dependency features,
platform configuration, async execution, or the repository backend.

For visible UI changes, smoke-test the release build in the real native
application. Exercise the changed path, including rendering, cursor, clipping,
focus, and scroll behavior as applicable. Unit tests do not replace a native UI
smoke test.

Keep the large virtualized fixture and its bounded-visible-row assertion. Do not
replace it with a small fixture that cannot expose full-file rendering scans.
Tests must not require network access, the developer's repository, or global
machine state.

Keep bundled third-party assets reproducible. Preserve their upstream version,
source URL, checksum, copyright notice, and complete license text. Packaging
must ship `THIRD_PARTY_NOTICES.md` and every referenced license; do not modify a
font with a reserved name unless the license's rename requirements are met.

If a required gate cannot run on the current platform, report exactly which
gate was skipped and why. Do not claim full validation.

## Git and commit granularity

Do not commit, amend, rebase, push, or open a PR unless explicitly requested.
Never rewrite shared history or stage unrelated user changes.

Use Conventional Commits:

```text
<type>(optional-scope): <concise imperative summary>
```

Preferred types:

- `feat`: user-visible capability;
- `fix`: behavior correction;
- `refactor`: responsibility or structure change without intended behavior
  change;
- `perf`: measured or clearly bounded performance improvement;
- `test`: test-only change;
- `docs`: documentation-only change;
- `build`: dependency, Cargo, or build configuration change;
- `ci`: CI workflow change;
- `chore`: maintenance that fits no more specific type.

Suggested scopes are `model`, `session`, `draft`, `diff`, `ui`, `markdown`, and
`gix`. Scopes are optional; use them when they clarify ownership.

Examples:

```text
refactor(session): encapsulate review state transitions
refactor(draft): extract the draft editor lifecycle
feat(gix): load an immutable worktree snapshot
fix(diff): preserve drag capture across batched events
perf(diff): cache per-file layout metrics
test(markdown): cover stale mixed-line anchors
build(deps): add the minimal gix feature set
```

One commit must represent one independently reviewable and revertible concern.
Apply these rules:

- Include implementation, its direct tests, and directly related documentation
  in the same commit.
- Do not put tests in a separate commit from the behavior they verify.
- Include `Cargo.toml` and its matching `Cargo.lock` change together.
- Keep a dependency upgrade separate from unrelated feature work.
- Keep substantial renames, generated formatting churn, or mechanical moves
  separate from semantic changes when mixing them would obscure review.
- Do not create one commit per file. Several files belong in one commit when
  they implement one behavior.
- Do not combine `ReviewSession` extraction, `DraftEditor` extraction, a Canvas
  interaction change, and a `gix` feature merely because they are part of one
  milestone. Each is a separate concern unless one cannot compile or be useful
  without the other.
- A preparatory refactor must be useful, behavior-preserving, and green on its
  own. Avoid speculative scaffolding commits.
- Each commit should compile and pass its relevant tests. Do not deliberately
  leave broken intermediate commits.
- Use a commit body when the reason, invariant, migration, or tradeoff is not
  obvious from the diff. Explain why, not a line-by-line summary.
- Mark an actual breaking public/domain change with `!` and explain the impact
  in the body.
- Before committing, inspect `git status --short`, the staged file list, and the
  staged diff. Stage only files belonging to the stated concern.

The current uncommitted PoC may be introduced as one coherent runnable baseline,
for example `feat: add local review proof of concept`. Do not manufacture a long
retroactive history solely to satisfy commit-count rules. Apply the concern rule
to subsequent changes.

## Definition of Done

A change is done only when:

- the requested behavior and relevant error paths are implemented;
- ownership remains within the architecture boundaries above;
- domain invariants remain valid and no stale data is silently discarded;
- focused regression tests cover the changed behavior;
- public behavior or developer workflow documentation is updated when needed;
- required validation gates pass without warnings;
- visible UI behavior has received an appropriate native smoke test;
- the diff contains no unrelated files, build output, debug logging, or stale
  implementation notes;
- the final handoff states what changed, what was tested, and any remaining
  limitation or skipped validation.
