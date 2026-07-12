use iced::keyboard::{self, key};
use iced::widget::{
    Space, button, checkbox, column, container, operation, responsive, row, rule, stack, text,
    text_editor,
};
use iced::{
    Alignment, Color, Element, Event, Font, Length, Size, Subscription, Task, Theme, time, window,
};
mod components;
mod diff_pane;
mod file_panel;
mod platform;
mod review_panel;
mod theme;
mod toast;
mod workspace_layout;

use self::components::{badge, comment_count_label, elided_label, empty_state};
use self::diff_pane::DiffPaneState;
use self::file_panel::{ChangedFilesPanel, FILE_LIST_ID, FILTER_ID, FileNavigation};
use self::platform::load_cjk_font;
use self::review_panel::{COMMENT_EDITOR_ID, COMMENTS_SCROLL_ID, ReviewPanelState};
use self::theme::*;
use self::toast::ToastState;
use self::workspace_layout::{
    COMPACT_WORKSPACE_WIDTH, DEFAULT_WORKSPACE_HEIGHT, DEFAULT_WORKSPACE_WIDTH, DIFF_PANEL_PADDING,
    MIN_WORKSPACE_HEIGHT, STATUS_BAR_HEIGHT, TOP_BAR_HEIGHT, WorkspaceLayout,
};

use crate::diff_view::{self, DiffEvent};
use crate::draft_editor::DraftEditor;
use crate::fixtures;
use crate::markdown::MarkdownExporter;
use crate::model::{CommentId, FileId, LineRange};
use crate::review_session::{NextUnviewed, ReviewSession, SavedDraft};
use crate::typography::CODE_FONT_BYTES;

struct GithopApp {
    session: ReviewSession,
    diff_pane: DiffPaneState,
    exporter: MarkdownExporter,
    files: ChangedFilesPanel,
    draft: DraftEditor,
    review_panel: ReviewPanelState,
    toast: ToastState,
}

#[derive(Debug, Clone)]
enum Message {
    FileFilterChanged(String),
    FileHideViewedChanged(bool),
    SelectFile(FileId),
    SetViewed(FileId, bool),
    ToggleViewedCurrent,
    SelectNextUnviewed,
    OpenComments,
    OpenExport,
    CloseReview,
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
    ToggleStale,
    DismissToast,
    Tick(time::Instant),
    Event(Event),
    Diff(DiffEvent),
}

pub(super) fn run() -> iced::Result {
    let application = iced::application(GithopApp::boot, GithopApp::update, GithopApp::view)
        .title("githop")
        .theme(Theme::Dark)
        .subscription(GithopApp::subscription)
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
        let (snapshot, review) = fixtures::demo();
        let diff_pane = DiffPaneState::new(&snapshot);
        (
            Self {
                session: ReviewSession::new(snapshot, review)
                    .expect("demo fixture must satisfy review invariants"),
                diff_pane,
                exporter: MarkdownExporter::default(),
                files: ChangedFilesPanel::default(),
                draft: DraftEditor::default(),
                review_panel: ReviewPanelState::default(),
                toast: ToastState::default(),
            },
            Task::none(),
        )
    }

    fn subscription(&self) -> Subscription<Message> {
        let events = iced::event::listen().map(Message::Event);
        let timer = self.toast.subscription().map(Message::Tick);
        Subscription::batch([events, timer])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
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
            Message::ToggleViewedCurrent => {
                self.session.toggle_selected_viewed();
            }
            Message::SelectNextUnviewed => self.select_next_unviewed(),
            Message::OpenComments => self.review_panel.open_comments(),
            Message::OpenExport => self.review_panel.open_export(),
            Message::CloseReview => {
                if !self.review_panel.try_close(self.has_unsaved_draft()) {
                    self.set_toast("Save or cancel the draft before closing");
                }
            }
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
                    self.set_toast("AI Prompt copied to clipboard");
                    return iced::clipboard::write(markdown);
                }
            }
            Message::ToggleStale => {
                if self.session.is_snapshot_stale() {
                    let (snapshot, _) = fixtures::demo();
                    match self.session.replace_snapshot(snapshot) {
                        Ok(()) => {
                            self.diff_pane.rebuild_metrics(self.session.snapshot());
                            self.set_toast("Demo snapshot reloaded (identity unchanged)");
                        }
                        Err(error) => self.set_toast(error.to_string()),
                    }
                } else {
                    self.session.mark_snapshot_stale();
                    self.set_toast("Worktree changed; the review snapshot remains fixed");
                }
            }
            Message::DismissToast => self.toast.dismiss(),
            Message::Tick(now) => {
                self.toast.expire(now);
            }
            Message::Event(event) => return self.handle_event(event),
            Message::Diff(event) => return self.handle_diff_event(event),
        }
        Task::none()
    }

    fn handle_event(&mut self, event: Event) -> Task<Message> {
        let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
            return Task::none();
        };

        match key.as_ref() {
            keyboard::Key::Character("/") if modifiers.is_empty() => operation::focus(FILTER_ID),
            keyboard::Key::Character(character)
                if character.eq_ignore_ascii_case("v") && modifiers.is_empty() =>
            {
                self.update(Message::ToggleViewedCurrent)
            }
            keyboard::Key::Named(key::Named::Escape) if self.draft.is_active() => {
                self.update(Message::CancelDraft)
            }
            _ => Task::none(),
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

    fn select_next_unviewed(&mut self) {
        let order = match self.files.navigation(&self.session) {
            FileNavigation::Ordered(order) => order,
            FileNavigation::NoPathMatches => {
                self.set_toast("No matching files to review");
                return;
            }
            FileNavigation::AllMatchingViewed => {
                self.set_toast(if self.files.has_filter() {
                    "All matching files are viewed"
                } else {
                    "All changed files are viewed"
                });
                return;
            }
        };
        match self.session.select_next_unviewed_in(&order) {
            NextUnviewed::Selected(file_id) => self.select_file(file_id),
            NextUnviewed::AllViewed => self.set_toast(if self.files.has_filter() {
                "All matching files are viewed"
            } else {
                "All changed files are viewed"
            }),
            NextUnviewed::CurrentRemainsUnviewed => {
                self.set_toast("No other unviewed files; the current file is still unviewed");
            }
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
            self.set_toast("Draft remains pinned; use Show lines to return to it");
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
        let review_open = self.review_panel.is_open();
        let layout = WorkspaceLayout::for_width(size.width, review_open);
        let draft_file = self.draft.anchor().map(|anchor| anchor.file_id);
        let body = row![
            self.files.view(
                &self.session,
                draft_file,
                layout.file_panel,
                layout.compact_labels,
                layout.file_path_columns,
            ),
            self.diff_panel(layout.compact_labels, layout.diff_path_columns),
            review_open.then(|| self.review_panel.view(
                layout.review_panel,
                &self.session,
                &self.draft,
                &self.diff_pane,
                &self.exporter,
            ))
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let application = column![self.top_bar(layout.compact_labels), body, self.status_bar()]
            .width(Length::Fill)
            .height(Length::Fill);

        let toast_layer: Element<'_, Message> = if let Some(message) = self.toast.message() {
            let notice = container(
                row![
                    text(message).size(13),
                    button(text("×").size(15))
                        .padding([2, 7])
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
                .padding(iced::Padding::default().bottom(34))
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Bottom)
                .into()
        } else {
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        stack![application, toast_layer].into()
    }

    fn top_bar(&self, compact_labels: bool) -> Element<'_, Message> {
        let snapshot = self.session.snapshot();
        let logo = container(text("G").size(17).color(Color::WHITE))
            .width(30)
            .height(30)
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center)
            .style(logo_style);

        let identity = column![
            text("githop").size(16).color(FOREGROUND),
            text(&snapshot.repository).size(10).color(MUTED),
        ]
        .spacing(1);

        let branch = container(
            row![
                text(&snapshot.base).font(Font::MONOSPACE).size(11),
                text("→").color(MUTED).size(12),
                text(&snapshot.head).font(Font::MONOSPACE).size(11),
            ]
            .align_y(Alignment::Center)
            .spacing(7),
        )
        .padding([5, 8])
        .style(surface_style);

        let stale = self
            .session
            .is_snapshot_stale()
            .then(|| badge("Worktree changed", WARNING));
        let draft = self
            .has_unsaved_draft()
            .then(|| badge("Unsaved draft", COMMENT));

        let refresh_or_demo = if self.session.is_snapshot_stale() {
            button(if compact_labels {
                "Reload"
            } else {
                "Reload demo"
            })
            .padding([6, 9])
            .style(subtle_button)
            .on_press(Message::ToggleStale)
        } else {
            button(if compact_labels {
                "Mark stale"
            } else {
                "Simulate worktree change"
            })
            .padding([6, 9])
            .style(subtle_button)
            .on_press(Message::ToggleStale)
        };

        let controls = row![
            refresh_or_demo,
            button("AI Prompt")
                .padding([6, 10])
                .style(subtle_button)
                .on_press(Message::OpenExport),
            button(text(format!("Review · {}", self.session.comments().len())))
                .padding([6, 11])
                .style(accent_button)
                .on_press(Message::OpenComments),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        container(
            row![
                logo,
                identity,
                branch,
                stale,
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
        .style(panel_style)
        .into()
    }

    fn diff_panel(&self, compact_labels: bool, path_columns: usize) -> Element<'_, Message> {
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

        let comment_count = self.session.comment_count_for(file.id);
        let path = elided_label(file.display_path(), path_columns, 13.0);
        let next_unviewed_label = if compact_labels {
            "Next"
        } else {
            "Next unviewed"
        };
        let diff_hint = if compact_labels {
            format!(
                "{} · {} rows · Drag lines · ⇧ wheel ↔",
                file.language,
                file.rows.len()
            )
        } else {
            format!(
                "{} · {} · {} rows · Drag any diff line · Shift+wheel horizontally",
                file.status.label(),
                file.language,
                file.rows.len()
            )
        };
        let header = column![
            row![
                badge(file.status.badge(), status_color(file.status)),
                path,
                Space::new().width(Length::Fill),
                text(format!("+{}", file.additions)).size(10).color(SUCCESS),
                text(format!("−{}", file.deletions)).size(10).color(DANGER),
                (comment_count > 0).then(|| badge(comment_count_label(comment_count), COMMENT)),
            ]
            .align_y(Alignment::Center)
            .spacing(7),
            row![
                checkbox(self.session.is_viewed(file.id))
                    .label("Viewed")
                    .on_toggle(move |viewed| Message::SetViewed(file.id, viewed))
                    .size(15)
                    .spacing(7),
                button(next_unviewed_label)
                    .padding([6, 8])
                    .style(subtle_button)
                    .on_press(Message::SelectNextUnviewed),
                text("·").color(MUTED),
                text(diff_hint).size(11).color(MUTED),
            ]
            .align_y(Alignment::Center)
            .spacing(7),
        ]
        .spacing(5);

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

        let diff = diff_view::view(
            file,
            metrics,
            self.session.review(),
            self.diff_pane.view_state(selected_bounds, focused_bounds),
        )
        .map(Message::Diff);

        container(column![header, rule::horizontal(1), diff].spacing(6))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(DIFF_PANEL_PADDING)
            .style(canvas_style)
            .into()
    }

    fn status_bar(&self) -> Element<'_, Message> {
        container(
            row![
                text(&self.session.snapshot().snapshot_id)
                    .font(Font::MONOSPACE)
                    .size(10)
                    .color(MUTED),
                self.session
                    .is_snapshot_stale()
                    .then(|| text("Snapshot fixed").size(10).color(WARNING)),
                Space::new().width(Length::Fill),
                text("/ Search   V Viewed   Esc Cancel   Cmd/Ctrl+Enter Save")
                    .size(10)
                    .color(MUTED),
            ]
            .align_y(Alignment::Center)
            .spacing(8),
        )
        .height(STATUS_BAR_HEIGHT)
        .width(Length::Fill)
        .padding([2, 8])
        .style(panel_style)
        .into()
    }
}

#[cfg(test)]
mod tests;
