# githop PoC

`githop` is a native, Rust-only proof of concept for reviewing a local diff and
turning line comments into a self-contained Markdown prompt for an AI.

This PoC intentionally uses mock diff data. It validates the interaction model
before the real `gix` backend is added.

## Included

- Native `iced` desktop UI using the `wgpu` renderer and Elm-style state updates
- Polished three-pane review workspace with review progress and file filtering
- Responsive, code-first pane sizing for compact and full-size windows
- Unified diff with old/new line numbers, change coloring, and comment markers
- Canvas-based virtualized diff rendering, including a 12,000-row stress fixture
- Line comments with visual-row drag selection, including mixed added/deleted ranges
- Comment jump, edit, and guarded delete interactions
- Fixed snapshot / stale-worktree interaction
- Draft-safe deterministic AI Prompt preview and clipboard export
- Japanese comment input with system CJK font fallback

## Run

```sh
cargo run --release
```

The initial fixture includes one Japanese review comment. Click anywhere on a
diff line for one line, or drag vertically from anywhere on it to select a range.
Saved comment dots remain in the gutter; use `Jump` in the review panel to return to their lines.
An unsaved draft deliberately disables AI Prompt copy until it is saved or
cancelled. Selecting another line replaces the selection and discards that
draft; drag when you want a multi-line range. `Escape` and `Cancel` both discard
the current draft while leaving saved comments untouched. Use `Shift` + wheel
to move horizontally through long lines.

## Architecture

The application uses Rust-style object composition instead of inheritance:

- `ReviewSession` owns the immutable snapshot and saved review transitions.
- `DraftEditor` owns the idle/new/editing draft state machine.
- `ChangedFilesPanel` and `ReviewPanelState` own their local presentation state.
- `DiffPaneState` owns layout metrics, scroll, focus, and drag cancellation state.
- `diff_view::layout` and `diff_view::render` isolate Canvas geometry and painting.
- `MarkdownExporter` owns deterministic Markdown projection policy.
- `GithopApp` remains the iced message and cross-object effect composition root.

See [`AGENTS.md`](AGENTS.md) for dependency direction, invariants, validation gates,
and commit-granularity rules.

## Validate

```sh
cargo fmt --check
cargo test --all-targets --all-features
cargo clippy --all-targets --all-features -- -D warnings
```

## Deliberately deferred

- Opening a real repository
- `gix` tree/index/worktree snapshots
- JSON persistence
- Re-anchoring stale comments
- Split diff and GitHub synchronization
