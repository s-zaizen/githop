use std::path::PathBuf;

use iced::keyboard::{self, key};
use iced::widget::{
    Space, button, column, container, opaque, operation, pick_list, responsive, row, rule, stack,
    text, text_editor,
};
use iced::{
    Alignment, Color, Element, Event, Font, Length, Size, Subscription, Task, Theme, time, window,
};
mod components;
mod diff_pane;
mod file_panel;
mod platform;
mod repository;
mod review_panel;
mod theme;
mod toast;
mod workspace_layout;

use self::components::{
    badge, centered_icon, comment_count_label, elided_label, empty_state, middle_elide,
};
use self::diff_pane::DiffPaneState;
use self::file_panel::{ChangedFilesPanel, FILE_LIST_ID, FILTER_ID};
use self::platform::{load_cjk_font, pick_repository};
#[cfg(test)]
use self::repository::LoadView;
use self::repository::{FolderSelection, LoadGeneration, RepositoryLoad, RepositoryRequest};
use self::review_panel::{COMMENT_EDITOR_ID, COMMENTS_SCROLL_ID, ReviewPanelState};
use self::theme::*;
use self::toast::ToastState;
use self::workspace_layout::{
    COMPACT_WORKSPACE_WIDTH, DEFAULT_WORKSPACE_HEIGHT, DEFAULT_WORKSPACE_WIDTH, DIFF_PANEL_PADDING,
    MIN_WORKSPACE_HEIGHT, TOP_BAR_HEIGHT, WorkspaceLayout,
};

#[cfg(test)]
use crate::backend::{ComparisonBranch, ComparisonPoint};
use crate::backend::{
    ComparisonBranchOption, ComparisonCatalog, ComparisonPointOption, ComparisonSelection,
    LoadedRepository, RepositoryLoadCancellation, RepositoryLoadError, load_repository,
};
use crate::diff_view::{self, DiffEvent};
use crate::draft_editor::DraftEditor;
#[cfg(test)]
use crate::fixtures;
use crate::markdown::MarkdownExporter;
#[cfg(test)]
use crate::model::RepoPath;
use crate::model::{CommentId, DiffSnapshot, FileId, LineRange, ReviewState};
use crate::review_session::{ReviewSession, SavedDraft};
use crate::typography::{
    BODY_SIZE, BRAND_SIZE, CAPTION_SIZE, CODE_FONT, CODE_FONT_BYTES, DIALOG_TITLE_SIZE, MICRO_SIZE,
    PRIMARY_SIZE, SECTION_SIZE,
};

struct GithopApp {
    session: ReviewSession,
    diff_pane: DiffPaneState,
    repository_root: Option<PathBuf>,
    repository_load: RepositoryLoad,
    repository_cancellation: Option<(LoadGeneration, RepositoryLoadCancellation)>,
    comparison: ComparisonCatalog,
    workspace_generation: u64,
    exporter: MarkdownExporter,
    files: ChangedFilesPanel,
    draft: DraftEditor,
    review_panel: ReviewPanelState,
    toast: ToastState,
}

#[derive(Debug, Clone)]
enum Message {
    OpenRepository,
    FolderPicked {
        generation: LoadGeneration,
        path: Option<PathBuf>,
    },
    ConfirmRepositoryLoad,
    CancelRepositoryLoad,
    ReloadRepository,
    RetryRepositoryLoad,
    SelectComparisonBranch(ComparisonBranchOption),
    SelectComparisonA(ComparisonPointOption),
    SelectComparisonB(ComparisonPointOption),
    RepositoryLoaded {
        generation: LoadGeneration,
        result: Box<Result<LoadedRepository, RepositoryLoadError>>,
    },
    FileFilterChanged(String),
    FileHideViewedChanged(bool),
    SelectFile(FileId),
    SetViewed(FileId, bool),
    OpenComments,
    OpenExport,
    ReturnToDraft,
    ShowDraftLines,
    DraftAction(text_editor::Action),
    SaveDraft,
    CancelDraft,
    JumpToComment(CommentId),
    EditComment(CommentId),
    RequestDeleteComment(CommentId),
    CancelDelete,
    DeleteComment(CommentId),
    CopyMarkdown,
    DismissToast,
    Tick(time::Instant),
    Event(Event),
    Diff {
        workspace_generation: u64,
        event: DiffEvent,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyboardShortcut {
    OpenRepository,
    ReloadRepository,
    FocusFileFilter,
    Escape,
}

fn keyboard_shortcut(
    key: keyboard::Key<&str>,
    modifiers: keyboard::Modifiers,
    repeat: bool,
) -> Option<KeyboardShortcut> {
    if repeat {
        return None;
    }

    if modifiers.is_empty() && matches!(key, keyboard::Key::Named(key::Named::Escape)) {
        return Some(KeyboardShortcut::Escape);
    }
    if modifiers != keyboard::Modifiers::COMMAND {
        return None;
    }

    match key {
        keyboard::Key::Character(character) if character.eq_ignore_ascii_case("o") => {
            Some(KeyboardShortcut::OpenRepository)
        }
        keyboard::Key::Character(character) if character.eq_ignore_ascii_case("r") => {
            Some(KeyboardShortcut::ReloadRepository)
        }
        keyboard::Key::Character(character) if character.eq_ignore_ascii_case("f") => {
            Some(KeyboardShortcut::FocusFileFilter)
        }
        _ => None,
    }
}

impl Message {
    fn changes_workspace(&self) -> bool {
        !matches!(
            self,
            Self::OpenRepository
                | Self::FolderPicked { .. }
                | Self::ConfirmRepositoryLoad
                | Self::CancelRepositoryLoad
                | Self::ReloadRepository
                | Self::RetryRepositoryLoad
                | Self::RepositoryLoaded { .. }
                | Self::DismissToast
                | Self::Tick(_)
                | Self::Event(Event::Window(window::Event::Focused))
        )
    }
}

pub(super) fn run() -> iced::Result {
    let application = iced::application(GithopApp::boot, GithopApp::update, GithopApp::view)
        .title("githop")
        .theme(Theme::Dark)
        .subscription(GithopApp::subscription)
        .settings(iced::Settings {
            default_text_size: BODY_SIZE.into(),
            ..iced::Settings::default()
        })
        .window(window::Settings {
            size: Size::new(DEFAULT_WORKSPACE_WIDTH, DEFAULT_WORKSPACE_HEIGHT),
            min_size: Some(Size::new(COMPACT_WORKSPACE_WIDTH, MIN_WORKSPACE_HEIGHT)),
            position: window::Position::Centered,
            ..Default::default()
        })
        .default_font(Font::DEFAULT)
        .font(CODE_FONT_BYTES);
    if let Some(font) = load_cjk_font() {
        application.font(font).run()
    } else {
        application.run()
    }
}

impl GithopApp {
    fn boot() -> (Self, Task<Message>) {
        let snapshot = DiffSnapshot {
            repository: "No repository open".into(),
            from_label: String::new(),
            to_label: String::new(),
            snapshot_id: String::new(),
            files: Vec::new(),
        };
        (
            Self::from_snapshot(snapshot, ReviewState::default(), None, 1),
            Task::none(),
        )
    }

    #[cfg(test)]
    fn boot_demo() -> (Self, Task<Message>) {
        let (snapshot, review) = fixtures::demo();
        (
            Self::from_snapshot(snapshot, review, Some(PathBuf::from("/demo/githop")), 1),
            Task::none(),
        )
    }

    fn from_snapshot(
        snapshot: DiffSnapshot,
        review: ReviewState,
        repository_root: Option<PathBuf>,
        workspace_generation: u64,
    ) -> Self {
        let diff_pane = DiffPaneState::new_for_workspace(&snapshot, workspace_generation);
        Self {
            session: ReviewSession::new(snapshot, review)
                .expect("application snapshot must satisfy review invariants"),
            diff_pane,
            repository_root,
            repository_load: RepositoryLoad::default(),
            repository_cancellation: None,
            comparison: ComparisonCatalog::default(),
            workspace_generation,
            exporter: MarkdownExporter::default(),
            files: ChangedFilesPanel::default(),
            draft: DraftEditor::default(),
            review_panel: ReviewPanelState::default(),
            toast: ToastState::default(),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let events = iced::event::listen().map(Message::Event);
        let timer = self.toast.subscription().map(Message::Tick);
        Subscription::batch([events, timer])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if self.repository_load.blocks_workspace() && message.changes_workspace() {
            return Task::none();
        }

        match message {
            Message::OpenRepository => return self.open_repository(),
            Message::FolderPicked { generation, path } => {
                return self.repository_folder_picked(generation, path);
            }
            Message::ConfirmRepositoryLoad => return self.confirm_repository_load(),
            Message::CancelRepositoryLoad => self.cancel_repository_load(),
            Message::ReloadRepository => return self.reload_repository(),
            Message::RetryRepositoryLoad => return self.retry_repository_load(),
            Message::SelectComparisonBranch(option) => {
                if option.branch() == self.comparison.selection().branch() {
                    return Task::none();
                }
                return self
                    .select_comparison(ComparisonSelection::for_branch(option.branch().clone()));
            }
            Message::SelectComparisonA(option) => {
                let selection = self.comparison.selection().with_a(option.point().clone());
                return self.select_comparison(selection);
            }
            Message::SelectComparisonB(option) => {
                let selection = self.comparison.selection().with_b(option.point().clone());
                return self.select_comparison(selection);
            }
            Message::RepositoryLoaded { generation, result } => {
                return self.repository_loaded(generation, *result);
            }
            Message::FileFilterChanged(value) => {
                self.files.set_filter(value);
                return operation::snap_to(FILE_LIST_ID, operation::RelativeOffset::START);
            }
            Message::FileHideViewedChanged(hide_viewed) => {
                self.files.set_hide_viewed(hide_viewed);
                return operation::snap_to(FILE_LIST_ID, operation::RelativeOffset::START);
            }
            Message::SelectFile(file_id) => self.select_file(file_id),
            Message::SetViewed(file_id, viewed) => {
                self.session.set_viewed(file_id, viewed);
            }
            Message::OpenComments => self.review_panel.open_comments(),
            Message::OpenExport => self.review_panel.open_export(),
            Message::ReturnToDraft => {
                self.review_panel.open_comments();
                return Task::batch([
                    operation::snap_to(COMMENTS_SCROLL_ID, operation::RelativeOffset::START),
                    operation::focus(COMMENT_EDITOR_ID),
                ]);
            }
            Message::ShowDraftLines => {
                if let Some(anchor) = self.draft.anchor() {
                    self.session.select_file(anchor.file_id);
                    if let Some(file) = self.session.file(anchor.file_id)
                        && let Some((row, _)) = file.normalized_bounds(anchor)
                    {
                        self.diff_pane.reveal_row(file, row);
                    }
                }
            }
            Message::DraftAction(action) => self.draft.perform(action),
            Message::SaveDraft => self.save_draft(),
            Message::CancelDraft => {
                if self.cancel_current_draft() {
                    self.set_toast("Draft discarded");
                }
            }
            Message::JumpToComment(id) => self.jump_to_comment(id),
            Message::EditComment(id) => {
                if self.edit_comment(id) {
                    return Task::batch([
                        operation::snap_to(COMMENTS_SCROLL_ID, operation::RelativeOffset::START),
                        operation::focus(COMMENT_EDITOR_ID),
                    ]);
                }
            }
            Message::RequestDeleteComment(id) => self.review_panel.request_delete(id),
            Message::CancelDelete => self.review_panel.clear_delete(),
            Message::DeleteComment(id) => self.delete_comment(id),
            Message::CopyMarkdown => {
                if self.has_unsaved_draft() {
                    self.set_toast("Save or cancel the draft before copying");
                } else if !self.session.comments().is_empty() {
                    let markdown = self.exporter.render(
                        self.session.snapshot(),
                        self.session.review(),
                        self.session.is_snapshot_stale(),
                    );
                    self.set_toast("AI prompt copied to clipboard");
                    return iced::clipboard::write(markdown);
                }
            }
            Message::DismissToast => self.toast.dismiss(),
            Message::Tick(now) => {
                self.toast.expire(now);
            }
            Message::Event(event) => return self.handle_event(event),
            Message::Diff {
                workspace_generation,
                event,
            } => {
                if workspace_generation == self.workspace_generation {
                    return self.handle_diff_event(event);
                }
            }
        }
        Task::none()
    }

    fn open_repository(&mut self) -> Task<Message> {
        if self.repository_load.is_busy() || !self.can_replace_repository() {
            return Task::none();
        }
        let generation = self.repository_load.begin_pick();
        let initial_directory = self.repository_root.clone();
        Task::perform(pick_repository(initial_directory), move |path| {
            Message::FolderPicked { generation, path }
        })
    }

    fn repository_folder_picked(
        &mut self,
        generation: LoadGeneration,
        path: Option<PathBuf>,
    ) -> Task<Message> {
        if self.has_unsaved_draft() {
            let _ = self
                .repository_load
                .folder_selected(generation, None, false);
            self.set_toast("Save or cancel the draft before opening a repository");
            return Task::none();
        }
        let needs_confirmation = self.has_saved_review();
        let selection = self
            .repository_load
            .folder_selected(generation, path, needs_confirmation);
        self.handle_folder_selection(selection)
    }

    fn reload_repository(&mut self) -> Task<Message> {
        if self.repository_load.is_busy() || !self.can_replace_repository() {
            return Task::none();
        }
        let Some(path) = self.repository_root.clone() else {
            self.set_toast("Open a repository before refreshing");
            return Task::none();
        };
        let needs_confirmation = self.has_saved_review();
        let selection = self.repository_load.begin_reload(
            path,
            self.comparison.selection().clone(),
            needs_confirmation,
        );
        self.handle_folder_selection(selection)
    }

    fn select_comparison(&mut self, comparison: ComparisonSelection) -> Task<Message> {
        if comparison == *self.comparison.selection()
            || self.repository_load.is_busy()
            || !self.can_replace_repository()
        {
            return Task::none();
        }
        let Some(path) = self.repository_root.clone() else {
            return Task::none();
        };
        let needs_confirmation = self.has_saved_review();
        let selection = self
            .repository_load
            .begin_reload(path, comparison, needs_confirmation);
        self.handle_folder_selection(selection)
    }

    fn retry_repository_load(&mut self) -> Task<Message> {
        if self.repository_load.is_busy() || !self.can_replace_repository() {
            return Task::none();
        }
        let needs_confirmation = self.has_saved_review();
        let selection = self.repository_load.retry(needs_confirmation);
        self.handle_folder_selection(selection)
    }

    fn confirm_repository_load(&mut self) -> Task<Message> {
        if self.has_unsaved_draft() {
            self.set_toast("Save or cancel the draft before replacing the review");
            return Task::none();
        }
        let Some((generation, request)) = self.repository_load.confirm() else {
            return Task::none();
        };
        self.repository_load_task(generation, request)
    }

    fn handle_folder_selection(&mut self, selection: FolderSelection) -> Task<Message> {
        match selection {
            FolderSelection::Load {
                generation,
                request,
            } => self.repository_load_task(generation, request),
            FolderSelection::Ignored | FolderSelection::Cancelled | FolderSelection::Confirm => {
                Task::none()
            }
        }
    }

    fn repository_load_task(
        &mut self,
        generation: LoadGeneration,
        request: RepositoryRequest,
    ) -> Task<Message> {
        if let Some((_, previous)) = self.repository_cancellation.take() {
            previous.cancel();
        }
        let cancellation = RepositoryLoadCancellation::default();
        self.repository_cancellation = Some((generation, cancellation.clone()));
        let (path, comparison) = request.into_parts();
        Task::perform(
            load_repository(path, comparison, cancellation),
            move |result| Message::RepositoryLoaded {
                generation,
                result: Box::new(result),
            },
        )
    }

    fn cancel_repository_load(&mut self) {
        if let Some((_, cancellation)) = self.repository_cancellation.take() {
            cancellation.cancel();
        }
        self.repository_load.cancel();
    }

    fn repository_loaded(
        &mut self,
        generation: LoadGeneration,
        result: Result<LoadedRepository, RepositoryLoadError>,
    ) -> Task<Message> {
        if !self.repository_load.is_current_load(generation) {
            return Task::none();
        }
        if matches!(
            self.repository_cancellation.as_ref(),
            Some((current, _)) if *current == generation
        ) {
            self.repository_cancellation = None;
        }
        let loaded = match result {
            Ok(loaded) => loaded,
            Err(error) => {
                self.repository_load.fail(generation, error.to_string());
                return Task::none();
            }
        };
        if self.has_unsaved_draft() {
            self.repository_load.fail(
                generation,
                "The repository changed while a draft was being edited",
            );
            return Task::none();
        }

        let LoadedRepository {
            root,
            snapshot,
            comparison,
        } = loaded;
        let next_workspace_generation = self.workspace_generation.wrapping_add(1).max(1);
        let diff_pane = DiffPaneState::new_for_workspace(&snapshot, next_workspace_generation);
        let session = match ReviewSession::new(snapshot, ReviewState::default()) {
            Ok(session) => session,
            Err(error) => {
                self.repository_load.fail(generation, error.to_string());
                return Task::none();
            }
        };
        let review_panel = ReviewPanelState::default();
        if !self.repository_load.finish(generation) {
            return Task::none();
        }

        self.session = session;
        self.diff_pane = diff_pane;
        self.repository_root = Some(root);
        self.comparison = comparison;
        self.workspace_generation = next_workspace_generation;
        self.files.reset_repository();
        self.draft = DraftEditor::default();
        self.review_panel = review_panel;
        self.set_toast("Review snapshot loaded");
        operation::snap_to(FILE_LIST_ID, operation::RelativeOffset::START)
    }

    fn can_replace_repository(&mut self) -> bool {
        if self.has_unsaved_draft() {
            self.set_toast("Save or cancel the draft before starting another review");
            false
        } else {
            true
        }
    }

    fn has_saved_review(&self) -> bool {
        self.repository_root.is_some()
            && (!self.session.comments().is_empty() || !self.session.review().viewed.is_empty())
    }

    fn handle_event(&mut self, event: Event) -> Task<Message> {
        if matches!(event, Event::Window(window::Event::Focused)) {
            if self.repository_root.is_some() {
                // The app cannot observe edits made while it was unfocused. Keep the
                // immutable review snapshot explicit and let Reload obtain a new one.
                self.session.mark_snapshot_stale();
            }
            return Task::none();
        }
        let Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            repeat,
            ..
        }) = event
        else {
            return Task::none();
        };
        let Some(shortcut) = keyboard_shortcut(key.as_ref(), modifiers, repeat) else {
            return Task::none();
        };

        match shortcut {
            KeyboardShortcut::OpenRepository => self.update(Message::OpenRepository),
            KeyboardShortcut::ReloadRepository => self.update(Message::ReloadRepository),
            KeyboardShortcut::FocusFileFilter => operation::focus(FILTER_ID),
            KeyboardShortcut::Escape => {
                if self.draft.is_active() {
                    self.update(Message::CancelDraft)
                } else if self.files.has_filter() {
                    self.update(Message::FileFilterChanged(String::new()))
                } else {
                    Task::none()
                }
            }
        }
    }

    fn handle_diff_event(&mut self, event: DiffEvent) -> Task<Message> {
        match event {
            DiffEvent::Begin {
                file_id,
                hunk_id,
                line_id,
                viewport_height,
            } => {
                let range = LineRange::single(file_id, hunk_id, line_id);
                let valid = self
                    .session
                    .file(file_id)
                    .and_then(|file| file.normalized_bounds(range))
                    .is_some();
                if valid {
                    self.session.select_file(file_id);
                    let discarded = self.draft.start_new(range).was_dirty();
                    self.diff_pane.begin_drag(viewport_height);
                    self.review_panel.open_comments();
                    if discarded {
                        self.set_toast("Previous draft discarded");
                    }
                    return operation::snap_to(
                        COMMENTS_SCROLL_ID,
                        operation::RelativeOffset::START,
                    );
                } else {
                    self.set_toast("This diff line cannot be selected");
                }
            }
            DiffEvent::Drag {
                target,
                hit_hunk_boundary,
                scroll_step,
                viewport_height,
            } => {
                self.diff_pane.set_viewport_height(viewport_height);
                if self.diff_pane.is_drag_active() {
                    self.scroll_diff_y(scroll_step, viewport_height);
                }
                if self.diff_pane.is_drag_active()
                    && let (Some(current), Some((file_id, hunk_id, line_id))) =
                        (self.draft.anchor(), target)
                {
                    let crossed_hunk = current.file_id != file_id || current.hunk_id != hunk_id;
                    if crossed_hunk || hit_hunk_boundary {
                        const NOTICE: &str = "Start a new selection in the next diff hunk";
                        if self.toast.message() != Some(NOTICE) {
                            self.set_toast(NOTICE);
                        }
                    }
                    if !crossed_hunk
                        && let Some(range) = self
                            .session
                            .extend_range(current, file_id, hunk_id, line_id)
                    {
                        self.draft.update_anchor(range);
                    }
                }
            }
            DiffEvent::End => {
                self.diff_pane.end_drag();
                if self.draft.is_active() {
                    return operation::focus(COMMENT_EDITOR_ID);
                }
            }
            DiffEvent::Cancel => {
                if self.cancel_current_draft() {
                    self.set_toast("Draft discarded");
                }
            }
            DiffEvent::Scroll {
                x,
                y,
                viewport_height,
                viewport_width,
            } => {
                if let Some(file) = self.session.selected_file() {
                    self.diff_pane
                        .apply_scroll(file, x, y, viewport_width, viewport_height);
                }
            }
        }
        Task::none()
    }

    fn scroll_diff_y(&mut self, step: f32, viewport_height: f32) {
        if let Some(file) = self.session.selected_file() {
            self.diff_pane.scroll_vertical(file, step, viewport_height);
        }
    }

    fn select_file(&mut self, file_id: FileId) {
        if !self.session.select_file(file_id) {
            return;
        }
        self.diff_pane.reset_for_file();
        if !self.has_unsaved_draft() {
            self.draft.discard();
        }
    }

    fn has_unsaved_draft(&self) -> bool {
        self.draft.is_dirty()
    }

    fn cancel_current_draft(&mut self) -> bool {
        let discarded = self.draft.discard().was_dirty();
        self.diff_pane.cancel_drag();
        discarded
    }

    fn save_draft(&mut self) {
        let Some(submission) = self.draft.submission() else {
            return;
        };
        match self.session.save_draft(submission) {
            Ok(SavedDraft::Updated(id)) => {
                self.draft.finish();
                self.diff_pane.focus_comment(id);
                self.set_toast(format!("C{:03} updated", id.0));
            }
            Ok(SavedDraft::Created(id)) => {
                self.draft.finish();
                self.diff_pane.focus_comment(id);
                self.set_toast(format!("C{:03} added", id.0));
            }
            Err(error) => self.set_toast(error.to_string()),
        }
    }

    fn jump_to_comment(&mut self, id: CommentId) {
        let Some(comment) = self.session.comment(id).cloned() else {
            return;
        };
        self.session.select_file(comment.anchor.file_id);
        self.diff_pane.focus_comment(id);
        self.review_panel.open_comments();
        self.diff_pane.reset_horizontal();
        if let Some(file) = self.session.file(comment.anchor.file_id)
            && let Some((row, _)) = file.normalized_bounds(comment.anchor)
        {
            self.diff_pane.reveal_row(file, row);
        }
        if self.has_unsaved_draft() {
            self.set_toast("Draft remains pinned; use Show selection to return to it");
        }
    }

    fn edit_comment(&mut self, id: CommentId) -> bool {
        if self.has_unsaved_draft() {
            self.set_toast("Save or cancel the current draft first");
            return false;
        }
        let Some(comment) = self.session.comment(id).cloned() else {
            return false;
        };
        self.jump_to_comment(id);
        self.draft.start_editing(&comment)
    }

    fn delete_comment(&mut self, id: CommentId) {
        self.session.remove_comment(id);
        self.review_panel.clear_delete();
        self.diff_pane.clear_focus_if(id);
        self.draft.clear_if_editing(id);
        self.set_toast(format!("C{:03} deleted", id.0));
    }

    fn set_toast(&mut self, message: impl Into<String>) {
        self.toast.show(message, time::Instant::now());
    }

    fn view(&self) -> Element<'_, Message> {
        responsive(|size| self.workspace(size)).into()
    }

    fn workspace(&self, size: Size) -> Element<'_, Message> {
        let has_repository = self.repository_root.is_some();
        let layout = WorkspaceLayout::for_width(size.width, has_repository);
        let draft_file = self.draft.anchor().map(|anchor| anchor.file_id);
        let body: Element<'_, Message> = if has_repository {
            row![
                self.files.view(
                    &self.session,
                    draft_file,
                    layout.file_panel,
                    layout.file_path_columns,
                ),
                self.diff_panel(layout.compact_diff_header, layout.diff_path_columns),
                self.review_panel.view(
                    layout.review_panel,
                    &self.session,
                    &self.draft,
                    &self.diff_pane,
                    &self.exporter,
                )
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        } else {
            self.diff_panel(layout.compact_diff_header, layout.diff_path_columns)
        };

        let application = column![self.top_bar(layout), body]
            .width(Length::Fill)
            .height(Length::Fill);

        let toast_layer: Element<'_, Message> = if let Some(message) = self.toast.message() {
            let notice = container(
                row![
                    text(message).size(PRIMARY_SIZE),
                    button(centered_icon("×", 15.0))
                        .width(ICON_BUTTON_SIZE)
                        .height(ICON_BUTTON_SIZE)
                        .padding(0)
                        .style(button::text)
                        .on_press(Message::DismissToast)
                ]
                .align_y(Alignment::Center)
                .spacing(10),
            )
            .padding([8, 12])
            .style(toast_style);

            container(notice)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(iced::Padding::default().bottom(12.0))
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Bottom)
                .into()
        } else {
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        let repository_layer = if self.repository_load.blocks_workspace() {
            opaque(self.repository_load.layer())
        } else {
            self.repository_load.layer()
        };
        stack![application, repository_layer, toast_layer].into()
    }

    fn top_bar(&self, layout: WorkspaceLayout) -> Element<'_, Message> {
        let snapshot = self.session.snapshot();
        let has_repository = self.repository_root.is_some();
        let busy = self.repository_load.blocks_workspace();
        let logo = container(text("G").size(BRAND_SIZE).color(Color::WHITE))
            .width(30)
            .height(30)
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center)
            .style(logo_style);

        let repository_name: Element<'_, Message> = if has_repository {
            text(middle_elide(snapshot.repository.as_str(), 16))
                .size(CAPTION_SIZE)
                .color(MUTED)
                .into()
        } else {
            text("No repository open")
                .size(CAPTION_SIZE)
                .color(MUTED)
                .into()
        };
        let identity: Element<'_, Message> = column![
            text("githop").size(DIALOG_TITLE_SIZE).color(FOREGROUND),
            repository_name,
        ]
        .spacing(1)
        .into();

        let comparison_controls: Element<'_, Message> = if has_repository {
            let branch_width = layout.branch_picker;
            let point_width = layout.point_picker;
            container(
                row![
                    pick_list(
                        self.comparison.branch_options(),
                        self.comparison.selected_branch(),
                        Message::SelectComparisonBranch,
                    )
                    .width(branch_width)
                    .padding([6, 8])
                    .text_size(BODY_SIZE)
                    .font(CODE_FONT)
                    .menu_height(360)
                    .style(comparison_picker_style),
                    pick_list(
                        self.comparison.a_options(),
                        self.comparison.selected_a(),
                        Message::SelectComparisonA,
                    )
                    .width(point_width)
                    .padding([6, 8])
                    .text_size(BODY_SIZE)
                    .font(CODE_FONT)
                    .menu_height(360)
                    .style(comparison_picker_style),
                    text("→").size(PRIMARY_SIZE).color(MUTED),
                    pick_list(
                        self.comparison.b_options(),
                        self.comparison.selected_b(),
                        Message::SelectComparisonB,
                    )
                    .width(point_width)
                    .padding([6, 8])
                    .text_size(BODY_SIZE)
                    .font(CODE_FONT)
                    .menu_height(360)
                    .style(comparison_picker_style),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            )
            .into()
        } else {
            container(text("Local review").size(BODY_SIZE).color(MUTED))
                .padding([5, 8])
                .style(surface_style)
                .into()
        };

        let draft = self.has_unsaved_draft().then(|| badge("Draft", COMMENT));

        let controls: Element<'_, Message> = if has_repository {
            row![
                button(text("Open repo").size(BODY_SIZE))
                    .padding(BUTTON_PADDING)
                    .style(subtle_button)
                    .on_press_maybe((!busy).then_some(Message::OpenRepository)),
                button(text("Refresh").size(BODY_SIZE))
                    .padding(BUTTON_PADDING)
                    .style(subtle_button)
                    .on_press_maybe((!busy).then_some(Message::ReloadRepository)),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
        } else {
            Space::new().into()
        };

        container(
            row![
                logo,
                identity,
                comparison_controls,
                draft,
                Space::new().width(Length::Fill),
                controls,
            ]
            .align_y(Alignment::Center)
            .spacing(9),
        )
        .height(TOP_BAR_HEIGHT)
        .width(Length::Fill)
        .padding([6, 8])
        .align_y(iced::alignment::Vertical::Center)
        .style(panel_style)
        .into()
    }

    fn diff_panel(&self, compact_labels: bool, path_columns: usize) -> Element<'_, Message> {
        if self.repository_root.is_none() {
            return container(
                column![
                    empty_state(
                        "Review a local Git repository",
                        "Open a repository, then choose a local history and comparison range.",
                    ),
                    button("Open repo")
                        .padding(PRIMARY_BUTTON_PADDING)
                        .style(accent_button)
                        .on_press_maybe(
                            (!self.repository_load.blocks_workspace())
                                .then_some(Message::OpenRepository),
                        ),
                ]
                .align_x(Alignment::Center)
                .spacing(12),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill)
            .style(canvas_style)
            .into();
        }
        if self.session.snapshot().files.is_empty() {
            return container(empty_state(
                "No changes",
                "The selected comparison has no diff.",
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill)
            .style(canvas_style)
            .into();
        }
        let Some(file) = self.session.selected_file() else {
            return container(empty_state(
                "No file selected",
                "Choose a changed file from the sidebar.",
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill)
            .style(canvas_style)
            .into();
        };
        let comment_count = self.session.comment_count_for(file.id);
        let viewed = self.session.is_viewed(file.id);
        let path = elided_label(file.display_path(), path_columns, PRIMARY_SIZE);
        let mut diff_hint = if !file.content.is_text() {
            "Content preview unavailable · Mark as viewed when done".to_owned()
        } else if !file.has_selectable_rows() {
            "No selectable lines · Mark as viewed when done".to_owned()
        } else if compact_labels {
            format!(
                "{} · {} rows · Drag to comment",
                file.language,
                file.rows.len()
            )
        } else {
            format!(
                "{} · {} rows · Drag lines to comment · Shift+wheel to pan horizontally",
                file.language,
                file.rows.len()
            )
        };
        if let Some((old_mode, new_mode)) = file.mode_change() {
            diff_hint.push_str(&format!(" · mode {old_mode:o}→{new_mode:o}"));
        }
        let header = column![
            row![
                badge(file.status.badge(), status_color(file.status)),
                path,
                Space::new().width(Length::Fill),
                text(format!("+{}", file.additions))
                    .size(MICRO_SIZE)
                    .color(SUCCESS),
                text(format!("−{}", file.deletions))
                    .size(MICRO_SIZE)
                    .color(DANGER),
                (comment_count > 0).then(|| badge(comment_count_label(comment_count), COMMENT)),
            ]
            .align_y(Alignment::Center)
            .spacing(7),
            row![
                button(
                    row![
                        container(text(if viewed { "✓" } else { " " }).size(BODY_SIZE))
                            .width(14)
                            .align_x(iced::alignment::Horizontal::Center),
                        text("Viewed").size(BODY_SIZE),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(4),
                )
                .padding(BUTTON_PADDING)
                .style(move |theme, status| toggle_button_style(theme, status, viewed))
                .on_press(Message::SetViewed(file.id, !viewed)),
                Space::new().width(Length::Fill),
                text(diff_hint).size(BODY_SIZE).color(MUTED),
            ]
            .align_y(Alignment::Center)
            .spacing(7),
        ]
        .spacing(5);

        if let Some(description) = file.content.non_text_description() {
            return container(
                column![
                    header,
                    rule::horizontal(1),
                    container(
                        column![
                            text("Content preview unavailable")
                                .size(SECTION_SIZE)
                                .color(FOREGROUND),
                            text(description).size(BODY_SIZE).color(MUTED),
                        ]
                        .align_x(Alignment::Center)
                        .spacing(5),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding([24, 12])
                    .center(Length::Fill)
                    .style(surface_style),
                ]
                .spacing(6),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(DIFF_PANEL_PADDING)
            .style(canvas_style)
            .into();
        }
        if !file.has_selectable_rows() {
            return container(
                column![
                    header,
                    rule::horizontal(1),
                    container(
                        column![
                            text("Empty text change")
                                .size(SECTION_SIZE)
                                .color(FOREGROUND),
                            text("This file has no lines to select. Mark it as viewed when you're done.")
                                .size(BODY_SIZE)
                                .color(MUTED),
                        ]
                        .align_x(Alignment::Center)
                        .spacing(5),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding([24, 12])
                    .center(Length::Fill)
                    .style(surface_style),
                ]
                .spacing(6),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(DIFF_PANEL_PADDING)
            .style(canvas_style)
            .into();
        }
        let Some(metrics) = self.diff_pane.metrics(file.id) else {
            return container(empty_state(
                "Diff layout unavailable",
                "Refresh the review snapshot to rebuild this file.",
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill)
            .style(canvas_style)
            .into();
        };

        let selected_bounds = self
            .draft
            .anchor()
            .filter(|anchor| anchor.file_id == file.id)
            .and_then(|anchor| file.normalized_bounds(anchor));
        let focused_bounds = self
            .diff_pane
            .focused_comment()
            .and_then(|id| self.session.comment(id))
            .map(|comment| comment.anchor)
            .filter(|anchor| anchor.file_id == file.id)
            .and_then(|anchor| file.normalized_bounds(anchor));

        let workspace_generation = self.workspace_generation;
        let diff = diff_view::view(
            file,
            metrics,
            self.session.review(),
            self.diff_pane.view_state(selected_bounds, focused_bounds),
        )
        .map(move |event| Message::Diff {
            workspace_generation,
            event,
        });

        container(column![header, rule::horizontal(1), diff].spacing(6))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(DIFF_PANEL_PADDING)
            .style(canvas_style)
            .into()
    }
}

#[cfg(test)]
mod tests;
