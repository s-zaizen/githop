use std::time::Duration;

use iced::keyboard::{self, key};
use iced::widget::{
    Space, button, checkbox, column, container, operation, responsive, row, rule, scrollable,
    stack, text, text_editor, text_input, tooltip,
};
use iced::{
    Alignment, Color, Element, Event, Font, Length, Size, Subscription, Task, Theme, time, window,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

mod diff_pane;
mod platform;
mod theme;
mod toast;

use self::diff_pane::DiffPaneState;
use self::platform::load_cjk_font;
use self::theme::*;
use self::toast::ToastState;

use crate::diff_view::{self, DiffEvent};
use crate::draft_editor::DraftEditor;
use crate::fixtures;
use crate::markdown::MarkdownExporter;
use crate::model::{CommentId, DiffFile, FileId, LineRange};
use crate::review_session::{NextUnviewed, ReviewSession, SavedDraft};

const COMPACT_WORKSPACE_WIDTH: f32 = 1080.0;
const COMFORTABLE_WORKSPACE_WIDTH: f32 = 1440.0;
const COMPACT_FILE_PANEL_WIDTH: f32 = 232.0;
const COMFORTABLE_FILE_PANEL_WIDTH: f32 = 278.0;
const COMPACT_REVIEW_PANEL_WIDTH: f32 = 320.0;
const COMFORTABLE_REVIEW_PANEL_WIDTH: f32 = 390.0;
const COMPACT_LABELS_UNTIL: f32 = 1280.0;
const DIFF_PANEL_PADDING: f32 = 8.0;
const FILE_PATH_RESERVED_WIDTH: f32 = 80.0;
const FILE_PATH_COLUMN_WIDTH: f32 = 7.2;
const DIFF_PATH_RESERVED_WIDTH: f32 = 220.0;
const DIFF_PATH_COLUMN_WIDTH: f32 = 8.4;
const FILE_FILTER_ID: &str = "file-filter";
const COMMENT_EDITOR_ID: &str = "comment-editor";
const COMMENTS_SCROLL_ID: &str = "review-comments";

#[derive(Clone, Copy, Debug, PartialEq)]
struct WorkspaceWidths {
    file_panel: f32,
    review_panel: f32,
    compact_labels: bool,
}

fn workspace_widths(available_width: f32) -> WorkspaceWidths {
    let progress = ((available_width - COMPACT_WORKSPACE_WIDTH)
        / (COMFORTABLE_WORKSPACE_WIDTH - COMPACT_WORKSPACE_WIDTH))
        .clamp(0.0, 1.0);

    WorkspaceWidths {
        file_panel: lerp(
            COMPACT_FILE_PANEL_WIDTH,
            COMFORTABLE_FILE_PANEL_WIDTH,
            progress,
        ),
        review_panel: lerp(
            COMPACT_REVIEW_PANEL_WIDTH,
            COMFORTABLE_REVIEW_PANEL_WIDTH,
            progress,
        ),
        compact_labels: available_width <= COMPACT_LABELS_UNTIL,
    }
}

fn lerp(start: f32, end: f32, progress: f32) -> f32 {
    start + (end - start) * progress
}

fn path_column_budget(total_width: f32, reserved_width: f32, column_width: f32) -> usize {
    (((total_width - reserved_width).max(column_width)) / column_width).floor() as usize
}

fn middle_elide(value: &str, max_columns: usize) -> String {
    if UnicodeWidthStr::width(value) <= max_columns {
        return value.to_owned();
    }
    if max_columns == 0 {
        return String::new();
    }
    if max_columns == 1 {
        return "…".to_owned();
    }

    let content_columns = max_columns - 1;
    let prefix_columns = content_columns / 3;
    let suffix_columns = content_columns - prefix_columns;
    let prefix_end = prefix_end_for_width(value, prefix_columns);
    let suffix_start = suffix_start_for_width(value, suffix_columns);

    format!("{}…{}", &value[..prefix_end], &value[suffix_start..])
}

fn prefix_end_for_width(value: &str, max_columns: usize) -> usize {
    let mut columns = 0;
    let mut end = 0;
    for (index, character) in value.char_indices() {
        let width = UnicodeWidthChar::width(character).unwrap_or(0);
        if columns + width > max_columns {
            break;
        }
        columns += width;
        end = index + character.len_utf8();
    }
    end
}

fn suffix_start_for_width(value: &str, max_columns: usize) -> usize {
    let mut columns = 0;
    let mut start = value.len();
    for (index, character) in value.char_indices().rev() {
        let width = UnicodeWidthChar::width(character).unwrap_or(0);
        if columns + width > max_columns {
            break;
        }
        columns += width;
        start = index;
    }
    start
}

fn path_label<'a>(path: &'a str, max_columns: usize, size: f32) -> Element<'a, Message> {
    tooltip(
        text(middle_elide(path, max_columns))
            .font(Font::MONOSPACE)
            .size(size)
            .color(FOREGROUND),
        container(
            text(path)
                .font(Font::MONOSPACE)
                .size(11)
                .wrapping(text::Wrapping::WordOrGlyph)
                .color(FOREGROUND),
        )
        .max_width(360)
        .padding([6, 8])
        .style(surface_style),
        tooltip::Position::Bottom,
    )
    .delay(Duration::from_millis(400))
    .into()
}

pub struct GithopApp {
    session: ReviewSession,
    diff_pane: DiffPaneState,
    exporter: MarkdownExporter,
    file_filter: String,
    draft: DraftEditor,
    review_tab: ReviewTab,
    review_panel_open: bool,
    toast: ToastState,
    confirm_delete: Option<CommentId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReviewTab {
    Comments,
    Export,
}

#[derive(Debug, Clone)]
pub enum Message {
    FileFilterChanged(String),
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

pub fn run() -> iced::Result {
    let application = iced::application(GithopApp::boot, GithopApp::update, GithopApp::view)
        .title("githop")
        .theme(Theme::Dark)
        .subscription(GithopApp::subscription)
        .window(window::Settings {
            size: Size::new(COMFORTABLE_WORKSPACE_WIDTH, 900.0),
            min_size: Some(Size::new(COMPACT_WORKSPACE_WIDTH, 680.0)),
            position: window::Position::Centered,
            ..Default::default()
        })
        .default_font(Font::DEFAULT);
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
                file_filter: String::new(),
                draft: DraftEditor::default(),
                review_tab: ReviewTab::Comments,
                review_panel_open: true,
                toast: ToastState::default(),
                confirm_delete: None,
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
            Message::FileFilterChanged(value) => self.file_filter = value,
            Message::SelectFile(file_id) => self.select_file(file_id),
            Message::SetViewed(file_id, viewed) => {
                self.session.set_viewed(file_id, viewed);
            }
            Message::ToggleViewedCurrent => {
                self.session.toggle_selected_viewed();
            }
            Message::SelectNextUnviewed => self.select_next_unviewed(),
            Message::OpenComments => {
                self.review_panel_open = true;
                self.review_tab = ReviewTab::Comments;
            }
            Message::OpenExport => {
                self.review_panel_open = true;
                self.review_tab = ReviewTab::Export;
            }
            Message::CloseReview => {
                if self.has_unsaved_draft() {
                    self.set_toast("Save or cancel the draft before closing");
                } else {
                    self.review_panel_open = false;
                }
            }
            Message::ReturnToDraft => {
                self.review_panel_open = true;
                self.review_tab = ReviewTab::Comments;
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
            Message::RequestDeleteComment(id) => self.confirm_delete = Some(id),
            Message::CancelDelete => self.confirm_delete = None,
            Message::DeleteComment(id) => self.delete_comment(id),
            Message::CopyMarkdown => {
                if self.has_unsaved_draft() {
                    self.set_toast("Save or cancel the draft before copying");
                } else if !self.session.comments().is_empty() {
                    let markdown = self
                        .exporter
                        .render(self.session.snapshot(), self.session.review());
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
            keyboard::Key::Character("/") if modifiers.is_empty() => {
                operation::focus(FILE_FILTER_ID)
            }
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
                    self.review_panel_open = true;
                    self.review_tab = ReviewTab::Comments;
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
        match self.session.select_next_unviewed() {
            NextUnviewed::Selected(file_id) => self.select_file(file_id),
            NextUnviewed::AllViewed => self.set_toast("All changed files are viewed"),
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
        self.review_panel_open = true;
        self.review_tab = ReviewTab::Comments;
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
        self.confirm_delete = None;
        self.diff_pane.clear_focus_if(id);
        self.draft.clear_if_editing(id);
        self.set_toast(format!("C{:03} deleted", id.0));
    }

    fn set_toast(&mut self, message: impl Into<String>) {
        self.toast.show(message, time::Instant::now());
    }

    fn anchor_label(&self, anchor: LineRange) -> String {
        let Some(file) = self.session.file(anchor.file_id) else {
            return "<missing file>".into();
        };
        let Some(spans) = file.line_spans(anchor) else {
            return format!("{} — outdated", file.display_path());
        };
        let location = match (spans.old, spans.new) {
            (Some(old), Some(new)) => format!(
                "{} · {}",
                line_span_label("old", old),
                line_span_label("new", new)
            ),
            (Some(old), None) => line_span_label("old", old),
            (None, Some(new)) => line_span_label("new", new),
            (None, None) => return format!("{} — outdated", file.display_path()),
        };
        format!("{} — {location}", file.display_path())
    }

    fn view(&self) -> Element<'_, Message> {
        responsive(|size| self.workspace(size)).into()
    }

    fn workspace(&self, size: Size) -> Element<'_, Message> {
        let widths = workspace_widths(size.width);
        let review_width = if self.review_panel_open {
            widths.review_panel
        } else {
            0.0
        };
        let diff_width = (size.width - widths.file_panel - review_width).max(0.0);
        let body = row![
            self.file_panel(widths.file_panel, widths.compact_labels),
            self.diff_panel(diff_width, widths.compact_labels),
            self.review_panel_open
                .then(|| self.review_panel(widths.review_panel))
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let application = column![self.top_bar(widths.compact_labels), body, self.status_bar()]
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
                .padding(iced::Padding::default().bottom(38))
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
        let logo = container(text("G").size(18).color(Color::WHITE))
            .width(34)
            .height(34)
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center)
            .style(logo_style);

        let identity = column![
            text("githop").size(17).color(FOREGROUND),
            text(&snapshot.repository).size(11).color(MUTED),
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
        .padding([6, 10])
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
            .padding([7, 11])
            .style(subtle_button)
            .on_press(Message::ToggleStale)
        } else {
            button(if compact_labels {
                "Mark stale"
            } else {
                "Simulate worktree change"
            })
            .padding([7, 11])
            .style(subtle_button)
            .on_press(Message::ToggleStale)
        };

        let controls = row![
            refresh_or_demo,
            button("AI Prompt")
                .padding([7, 12])
                .style(subtle_button)
                .on_press(Message::OpenExport),
            button(text(format!("Review · {}", self.session.comments().len())))
                .padding([7, 13])
                .style(accent_button)
                .on_press(Message::OpenComments),
        ]
        .spacing(8)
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
            .spacing(11),
        )
        .height(56)
        .width(Length::Fill)
        .padding([7, 10])
        .style(panel_style)
        .into()
    }

    fn file_panel(&self, width: f32, compact_labels: bool) -> Element<'_, Message> {
        let snapshot = self.session.snapshot();
        let review = self.session.review();
        let file_count = snapshot.files.len();
        let viewed_count = review.viewed.len().min(file_count);
        let additions: usize = snapshot.files.iter().map(|file| file.additions).sum();
        let deletions: usize = snapshot.files.iter().map(|file| file.deletions).sum();

        let heading = column![
            row![
                text("Changed files").size(15).color(FOREGROUND),
                badge(file_count.to_string(), MUTED),
                Space::new().width(Length::Fill),
                text(format!("Viewed {viewed_count}/{file_count}"))
                    .size(11)
                    .color(MUTED),
            ]
            .align_y(Alignment::Center)
            .spacing(7),
            row![
                text(format!("+{additions}")).size(11).color(SUCCESS),
                text(format!("−{deletions}")).size(11).color(DANGER),
                text(comment_count_label(self.session.comments().len()))
                    .size(11)
                    .color(MUTED),
            ]
            .spacing(9),
            text_input("Search changed files…", &self.file_filter)
                .id(FILE_FILTER_ID)
                .on_input(Message::FileFilterChanged)
                .padding([8, 10])
                .size(13)
                .style(input_style),
        ]
        .spacing(8);

        let filter = self.file_filter.to_lowercase();
        let draft_file = self.draft.anchor().map(|anchor| anchor.file_id);
        let path_columns =
            path_column_budget(width, FILE_PATH_RESERVED_WIDTH, FILE_PATH_COLUMN_WIDTH);
        let matching: Vec<&DiffFile> = snapshot
            .files
            .iter()
            .filter(|file| {
                filter.is_empty() || file.display_path().to_lowercase().contains(&filter)
            })
            .collect();

        let files: Element<'_, Message> = if snapshot.files.is_empty() {
            empty_state("No changed files", "The selected comparison has no diff.")
        } else if matching.is_empty() {
            column![
                empty_state("No matching files", "Try another path or clear the filter."),
                button("Clear filter")
                    .style(subtle_button)
                    .on_press(Message::FileFilterChanged(String::new()))
            ]
            .spacing(10)
            .into()
        } else {
            let mut list = column![].spacing(5);
            for file in matching {
                list = list.push(self.file_row(
                    file,
                    draft_file == Some(file.id),
                    compact_labels,
                    path_columns,
                ));
            }
            scrollable(list)
                .height(Length::Fill)
                .width(Length::Fill)
                .into()
        };

        container(column![heading, rule::horizontal(1), files].spacing(11))
            .width(width)
            .height(Length::Fill)
            .padding(10)
            .style(panel_style)
            .into()
    }

    fn file_row<'a>(
        &'a self,
        file: &'a DiffFile,
        has_draft: bool,
        compact_labels: bool,
        path_columns: usize,
    ) -> Element<'a, Message> {
        let selected = self.session.selected_file_id() == Some(file.id);
        let viewed = self.session.is_viewed(file.id);
        let comments = self.session.comment_count_for(file.id);
        let comment_label = if compact_labels {
            format!("C{comments}")
        } else {
            comment_count_label(comments)
        };
        let path = path_label(file.display_path(), path_columns, 12.0);

        let meta = row![
            text(format!("+{}", file.additions)).size(10).color(SUCCESS),
            text(format!("−{}", file.deletions)).size(10).color(DANGER),
            (comments > 0).then(|| text(comment_label).size(10).color(COMMENT)),
            has_draft.then(|| text(if compact_labels { "●" } else { "● draft" })
                .size(10)
                .color(COMMENT)),
            viewed.then(|| text(if compact_labels { "✓" } else { "✓ viewed" })
                .size(10)
                .color(SUCCESS)),
        ]
        .spacing(7);

        let content = row![
            badge(file.status.badge(), status_color(file.status)),
            column![path, meta,].spacing(4).width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .spacing(9);

        button(content)
            .width(Length::Fill)
            .padding([9, 10])
            .style(move |theme, status| file_button_style(theme, status, selected))
            .on_press(Message::SelectFile(file.id))
            .into()
    }

    fn diff_panel(&self, width: f32, compact_labels: bool) -> Element<'_, Message> {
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
        let path_columns =
            path_column_budget(width, DIFF_PATH_RESERVED_WIDTH, DIFF_PATH_COLUMN_WIDTH);
        let path = path_label(file.display_path(), path_columns, 14.0);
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
                text(format!("+{}", file.additions)).size(11).color(SUCCESS),
                text(format!("−{}", file.deletions)).size(11).color(DANGER),
                (comment_count > 0).then(|| badge(comment_count_label(comment_count), COMMENT)),
            ]
            .align_y(Alignment::Center)
            .spacing(9),
            row![
                checkbox(self.session.is_viewed(file.id))
                    .label("Viewed")
                    .on_toggle(move |viewed| Message::SetViewed(file.id, viewed))
                    .size(15)
                    .spacing(7),
                button(next_unviewed_label)
                    .padding([4, 8])
                    .style(subtle_button)
                    .on_press(Message::SelectNextUnviewed),
                text("·").color(MUTED),
                text(diff_hint).size(11).color(MUTED),
            ]
            .align_y(Alignment::Center)
            .spacing(9),
        ]
        .spacing(6);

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

        container(column![header, rule::horizontal(1), diff].spacing(8))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(DIFF_PANEL_PADDING)
            .style(canvas_style)
            .into()
    }

    fn review_panel(&self, width: f32) -> Element<'_, Message> {
        let close = button("×")
            .padding([3, 8])
            .style(button::text)
            .on_press_maybe((!self.has_unsaved_draft()).then_some(Message::CloseReview));
        let header = row![
            text("Review").size(16).color(FOREGROUND),
            self.has_unsaved_draft().then(|| badge("Draft", COMMENT)),
            Space::new().width(Length::Fill),
            close,
        ]
        .align_y(Alignment::Center)
        .spacing(8);

        let tabs = row![
            button(text(format!("Comments  {}", self.session.comments().len())))
                .width(Length::Fill)
                .padding([8, 10])
                .style(move |theme, status| {
                    tab_button_style(theme, status, self.review_tab == ReviewTab::Comments)
                })
                .on_press(Message::OpenComments),
            button("AI Prompt")
                .width(Length::Fill)
                .padding([8, 10])
                .style(move |theme, status| {
                    tab_button_style(theme, status, self.review_tab == ReviewTab::Export)
                })
                .on_press(Message::OpenExport),
        ]
        .spacing(6);

        let content = match self.review_tab {
            ReviewTab::Comments => self.comments_panel(),
            ReviewTab::Export => self.export_panel(),
        };

        container(column![header, tabs, content].spacing(10))
            .width(width)
            .height(Length::Fill)
            .padding(10)
            .style(panel_style)
            .into()
    }

    fn comments_panel(&self) -> Element<'_, Message> {
        let draft: Element<'_, Message> = if let Some(anchor) = self.draft.anchor() {
            let editing_comment = self.draft.editing_comment();
            let editing_label = editing_comment.map_or_else(
                || "NEW COMMENT".to_owned(),
                |id| format!("EDIT C{:03}", id.0),
            );
            let helper = if self.has_unsaved_draft() {
                "Selecting new lines will discard this unsaved draft."
            } else if anchor.start == anchor.end {
                "Click another line to replace this selection, or drag for a range."
            } else {
                "Drag a new range to replace this selection."
            };
            let helper_color = if self.has_unsaved_draft() {
                WARNING
            } else {
                MUTED
            };
            let can_save = self.draft.can_save();
            let content = self
                .draft
                .content()
                .expect("active draft has editor content");

            container(
                column![
                    row![
                        text(editing_label).size(10).color(ACCENT),
                        Space::new().width(Length::Fill),
                        button("Show lines")
                            .padding([3, 7])
                            .style(button::text)
                            .on_press(Message::ShowDraftLines),
                    ]
                    .align_y(Alignment::Center),
                    text(self.anchor_label(anchor))
                        .font(Font::MONOSPACE)
                        .size(10)
                        .color(MUTED),
                    text(helper).size(10).color(helper_color),
                    text_editor(content)
                        .id(COMMENT_EDITOR_ID)
                        .placeholder("What should the AI change or verify?")
                        .height(120)
                        .padding(9)
                        .size(13)
                        .on_action(Message::DraftAction)
                        .key_binding(draft_key_binding)
                        .style(editor_style),
                    row![
                        button("Cancel")
                            .padding([6, 9])
                            .style(subtle_button)
                            .on_press(Message::CancelDraft),
                        text("⌘/Ctrl + Enter").size(10).color(MUTED),
                        Space::new().width(Length::Fill),
                        button(if editing_comment.is_some() {
                            "Save changes"
                        } else {
                            "Add comment"
                        })
                        .padding([7, 11])
                        .style(accent_button)
                        .on_press_maybe(can_save.then_some(Message::SaveDraft)),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                ]
                .spacing(7),
            )
            .padding(11)
            .style(accent_card_style)
            .into()
        } else {
            container(
                column![
                    text("Comment on the diff").size(13).color(FOREGROUND),
                    text("Click any diff line for one line, or drag it for a range.")
                        .size(10)
                        .color(MUTED),
                ]
                .spacing(4),
            )
            .padding(10)
            .style(accent_soft_style)
            .into()
        };

        let saved_heading = row![
            text("Saved comments").size(13).color(FOREGROUND),
            badge(self.session.comments().len().to_string(), MUTED),
        ]
        .spacing(7)
        .align_y(Alignment::Center);

        let saved: Element<'_, Message> = if self.session.comments().is_empty() {
            empty_state(
                "No comments yet",
                "Select one or more diff lines to start a review.",
            )
        } else {
            let mut cards = column![].spacing(7);
            for comment in self.session.comments() {
                cards = cards.push(self.comment_card(comment));
            }
            cards.into()
        };

        scrollable(column![draft, saved_heading, saved].spacing(10))
            .id(COMMENTS_SCROLL_ID)
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    }

    fn comment_card<'a>(
        &'a self,
        comment: &'a crate::model::ReviewComment,
    ) -> Element<'a, Message> {
        let focused = self.diff_pane.focused_comment() == Some(comment.id);
        let editing = self.draft.editing_comment() == Some(comment.id);
        let delete_controls: Element<'_, Message> = if self.confirm_delete == Some(comment.id) {
            row![
                button(text("Delete now").color(DANGER))
                    .padding([3, 5])
                    .style(button::text)
                    .on_press(Message::DeleteComment(comment.id)),
                button("Keep")
                    .padding([3, 5])
                    .style(button::text)
                    .on_press(Message::CancelDelete),
            ]
            .spacing(5)
            .into()
        } else {
            row![
                button("Edit")
                    .padding([3, 5])
                    .style(button::text)
                    .on_press_maybe((!editing).then_some(Message::EditComment(comment.id))),
                button("Delete")
                    .padding([3, 5])
                    .style(button::text)
                    .on_press(Message::RequestDeleteComment(comment.id)),
            ]
            .spacing(5)
            .into()
        };

        container(
            column![
                row![
                    badge(format!("C{:03}", comment.id.0), COMMENT),
                    editing.then(|| badge("Editing", ACCENT)),
                    Space::new().width(Length::Fill),
                    button("Jump")
                        .padding([3, 6])
                        .style(button::text)
                        .on_press(Message::JumpToComment(comment.id)),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
                button(
                    text(self.anchor_label(comment.anchor))
                        .font(Font::MONOSPACE)
                        .size(10)
                        .color(MUTED),
                )
                .padding(0)
                .style(button::text)
                .on_press(Message::JumpToComment(comment.id)),
                text(&comment.body).size(12).color(FOREGROUND),
                delete_controls,
            ]
            .spacing(6),
        )
        .padding(10)
        .style(move |_theme| comment_card_style(focused))
        .into()
    }

    fn export_panel(&self) -> Element<'_, Message> {
        let markdown = self
            .exporter
            .render(self.session.snapshot(), self.session.review());
        let has_comments = !self.session.comments().is_empty();
        let can_copy = has_comments && !self.has_unsaved_draft();
        let file_count = self
            .session
            .snapshot()
            .files
            .iter()
            .filter(|file| self.session.comment_count_for(file.id) > 0)
            .count();
        let outdated = self
            .session
            .comments()
            .iter()
            .filter(|comment| {
                self.session
                    .file(comment.anchor.file_id)
                    .and_then(|file| file.normalized_bounds(comment.anchor))
                    .is_none()
            })
            .count();

        let warning = self.has_unsaved_draft().then(|| {
            container(
                column![
                    text("Unsaved draft is not included")
                        .size(12)
                        .color(FOREGROUND),
                    text("Save or cancel it before copying the AI prompt.")
                        .size(10)
                        .color(MUTED),
                    button("Return to draft")
                        .padding([5, 8])
                        .style(subtle_button)
                        .on_press(Message::ReturnToDraft),
                ]
                .spacing(5),
            )
            .padding(10)
            .style(warning_style)
        });

        let actions = row![
            button("Copy AI Prompt")
                .padding([8, 12])
                .style(accent_button)
                .on_press_maybe(can_copy.then_some(Message::CopyMarkdown)),
            Space::new().width(Length::Fill),
            badge("Fixed snapshot", SUCCESS),
        ]
        .align_y(Alignment::Center);

        let stats = row![
            text(comment_count_label(self.session.comments().len()))
                .size(10)
                .color(MUTED),
            text(format!("{file_count} files")).size(10).color(MUTED),
            text(format!("{outdated} outdated"))
                .size(10)
                .color(if outdated == 0 { MUTED } else { WARNING }),
            text(format!("{} chars", markdown.chars().count()))
                .size(10)
                .color(MUTED),
        ]
        .spacing(9);

        let preview: Element<'_, Message> = if has_comments {
            let content = container(
                text(markdown)
                    .font(Font::MONOSPACE)
                    .size(10)
                    .color(FOREGROUND),
            )
            .padding(9);
            scrollable::Scrollable::with_direction(
                content,
                scrollable::Direction::Both {
                    vertical: scrollable::Scrollbar::new().width(8).scroller_width(8),
                    horizontal: scrollable::Scrollbar::new().width(8).scroller_width(8),
                },
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .style(dark_scroll_style)
            .into()
        } else {
            empty_state(
                "Nothing to export",
                "Add at least one review comment to build an AI prompt.",
            )
        };

        column![warning, actions, stats, preview]
            .spacing(9)
            .height(Length::Fill)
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
            .spacing(9),
        )
        .height(26)
        .width(Length::Fill)
        .padding([3, 10])
        .style(panel_style)
        .into()
    }
}

fn line_span_label(side: &str, (start, end): (u32, u32)) -> String {
    if start == end {
        format!("{side} line {start}")
    } else {
        format!("{side} lines {start}-{end}")
    }
}

fn comment_count_label(count: usize) -> String {
    if count == 1 {
        "1 comment".to_owned()
    } else {
        format!("{count} comments")
    }
}

fn draft_key_binding(event: text_editor::KeyPress) -> Option<text_editor::Binding<Message>> {
    if matches!(&event.key, keyboard::Key::Named(key::Named::Enter))
        && (event.modifiers.command() || event.modifiers.control())
    {
        Some(text_editor::Binding::Custom(Message::SaveDraft))
    } else if matches!(&event.key, keyboard::Key::Named(key::Named::Escape)) {
        Some(text_editor::Binding::Custom(Message::CancelDraft))
    } else {
        text_editor::Binding::from_key_press(event)
    }
}

fn badge(label: impl Into<String>, color: Color) -> Element<'static, Message> {
    container(text(label.into()).size(10).color(color))
        .padding([3, 7])
        .style(move |_theme| badge_style(color))
        .into()
}

fn empty_state(title: &'static str, description: &'static str) -> Element<'static, Message> {
    container(
        column![
            text(title).size(13).color(FOREGROUND),
            text(description).size(11).color(MUTED),
        ]
        .align_x(Alignment::Center)
        .spacing(5),
    )
    .width(Length::Fill)
    .padding([24, 12])
    .center_x(Length::Fill)
    .style(surface_style)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> GithopApp {
        GithopApp::boot().0
    }

    fn target(session: &ReviewSession, file_id: FileId, row: usize) -> LineRange {
        let file = session.file(file_id).expect("fixture file exists");
        let row = &file.rows[row];
        LineRange::single(file_id, row.hunk_id, row.id)
    }

    fn dispatch(app: &mut GithopApp, message: Message) {
        drop(app.update(message));
    }

    #[test]
    fn workspace_widths_clamp_and_interpolate_between_supported_sizes() {
        assert_eq!(
            workspace_widths(COMPACT_WORKSPACE_WIDTH - 200.0),
            WorkspaceWidths {
                file_panel: COMPACT_FILE_PANEL_WIDTH,
                review_panel: COMPACT_REVIEW_PANEL_WIDTH,
                compact_labels: true,
            }
        );
        assert_eq!(
            workspace_widths(COMFORTABLE_WORKSPACE_WIDTH + 200.0),
            WorkspaceWidths {
                file_panel: COMFORTABLE_FILE_PANEL_WIDTH,
                review_panel: COMFORTABLE_REVIEW_PANEL_WIDTH,
                compact_labels: false,
            }
        );

        let midpoint = workspace_widths(
            COMPACT_WORKSPACE_WIDTH + (COMFORTABLE_WORKSPACE_WIDTH - COMPACT_WORKSPACE_WIDTH) / 2.0,
        );
        assert_eq!(
            midpoint,
            WorkspaceWidths {
                file_panel: (COMPACT_FILE_PANEL_WIDTH + COMFORTABLE_FILE_PANEL_WIDTH) / 2.0,
                review_panel: (COMPACT_REVIEW_PANEL_WIDTH + COMFORTABLE_REVIEW_PANEL_WIDTH) / 2.0,
                compact_labels: true,
            }
        );

        assert!(workspace_widths(COMPACT_LABELS_UNTIL).compact_labels);
        assert!(!workspace_widths(COMPACT_LABELS_UNTIL + 1.0).compact_labels);
    }

    #[test]
    fn minimum_workspace_keeps_a_wide_diff_canvas() {
        let widths = workspace_widths(COMPACT_WORKSPACE_WIDTH);
        let diff_panel = COMPACT_WORKSPACE_WIDTH - widths.file_panel - widths.review_panel;
        let diff_canvas = diff_panel - 2.0 * DIFF_PANEL_PADDING;

        assert!(diff_panel >= 528.0);
        assert!(diff_canvas >= 512.0);
    }

    #[test]
    fn path_budgets_and_middle_elision_bound_long_unicode_paths() {
        assert_eq!(
            path_column_budget(
                COMPACT_FILE_PANEL_WIDTH,
                FILE_PATH_RESERVED_WIDTH,
                FILE_PATH_COLUMN_WIDTH,
            ),
            21
        );
        assert_eq!(
            path_column_budget(528.0, DIFF_PATH_RESERVED_WIDTH, DIFF_PATH_COLUMN_WIDTH,),
            36
        );

        let path = "src/非常に長いディレクトリ名/review/important_component.rs";
        let elided = middle_elide(path, 24);
        assert!(UnicodeWidthStr::width(elided.as_str()) <= 24);
        assert!(elided.starts_with("src/"));
        assert!(elided.ends_with("component.rs"));
        assert!(elided.contains('…'));
        assert_eq!(middle_elide("src/lib.rs", 24), "src/lib.rs");
        assert_eq!(middle_elide(path, 1), "…");
        assert_eq!(middle_elide(path, 0), "");
    }

    #[test]
    fn diff_begin_discards_unsaved_draft_without_touching_saved_comments() {
        let mut app = app();
        let saved = app.session.comments().to_vec();
        assert!(app.edit_comment(saved[0].id));
        app.draft.replace_body("unsaved feedback");
        let next = target(&app.session, FileId(0), 4);

        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Begin {
                file_id: next.file_id,
                hunk_id: next.hunk_id,
                line_id: next.start,
                viewport_height: 500.0,
            }),
        );

        assert_eq!(app.draft.anchor(), Some(next));
        assert_eq!(app.draft.body().as_deref(), Some(""));
        assert_eq!(app.draft.editing_comment(), None);
        assert_eq!(app.session.comments().len(), saved.len());
        assert_eq!(app.toast.message(), Some("Previous draft discarded"));
    }

    #[test]
    fn a_second_drag_replaces_the_first_and_selects_a_mixed_visual_range() {
        let mut app = app();
        let first_start = target(&app.session, FileId(0), 1);
        let first_end = target(&app.session, FileId(0), 2);
        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Begin {
                file_id: first_start.file_id,
                hunk_id: first_start.hunk_id,
                line_id: first_start.start,
                viewport_height: 500.0,
            }),
        );
        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Drag {
                target: Some((first_end.file_id, first_end.hunk_id, first_end.end)),
                hit_hunk_boundary: false,
                scroll_step: 0.0,
                viewport_height: 500.0,
            }),
        );
        dispatch(&mut app, Message::Diff(DiffEvent::End));

        let mixed_start = target(&app.session, FileId(0), 3);
        let mixed_end = target(&app.session, FileId(0), 5);
        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Begin {
                file_id: mixed_start.file_id,
                hunk_id: mixed_start.hunk_id,
                line_id: mixed_start.start,
                viewport_height: 500.0,
            }),
        );
        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Drag {
                target: Some((mixed_end.file_id, mixed_end.hunk_id, mixed_end.end)),
                hit_hunk_boundary: false,
                scroll_step: 0.0,
                viewport_height: 500.0,
            }),
        );
        dispatch(&mut app, Message::Diff(DiffEvent::End));

        let range = app.draft.anchor().expect("second range");
        assert_eq!((range.start, range.end), (mixed_start.start, mixed_end.end));
        assert_eq!(
            app.session
                .file(range.file_id)
                .and_then(|file| file.normalized_bounds(range)),
            Some((3, 5))
        );
        assert!(!app.diff_pane.is_drag_active());
    }

    #[test]
    fn crossing_a_hunk_clamps_the_range_and_explains_how_to_continue() {
        let mut app = app();
        let start = target(&app.session, FileId(0), 3);
        let first_hunk_end = target(&app.session, FileId(0), 10);
        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Begin {
                file_id: start.file_id,
                hunk_id: start.hunk_id,
                line_id: start.start,
                viewport_height: 500.0,
            }),
        );
        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Drag {
                target: Some((
                    first_hunk_end.file_id,
                    first_hunk_end.hunk_id,
                    first_hunk_end.end,
                )),
                hit_hunk_boundary: true,
                scroll_step: 0.0,
                viewport_height: 500.0,
            }),
        );

        assert_eq!(
            app.draft.anchor().map(|range| (range.start, range.end)),
            Some((start.start, first_hunk_end.end))
        );
        assert_eq!(
            app.toast.message(),
            Some("Start a new selection in the next diff hunk")
        );
    }

    #[test]
    fn cancelled_drags_ignore_late_auto_scroll_messages() {
        let mut app = app();
        let start = target(&app.session, FileId(0), 3);
        let epoch_before = app.diff_pane.drag_epoch();
        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Begin {
                file_id: start.file_id,
                hunk_id: start.hunk_id,
                line_id: start.start,
                viewport_height: 100.0,
            }),
        );
        dispatch(&mut app, Message::Diff(DiffEvent::Cancel));
        let scroll_before = app.diff_pane.scroll_offsets().1;
        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Drag {
                target: None,
                hit_hunk_boundary: false,
                scroll_step: 100.0,
                viewport_height: 100.0,
            }),
        );

        assert!(!app.diff_pane.is_drag_active());
        assert_eq!(app.diff_pane.drag_epoch(), epoch_before.wrapping_add(1));
        assert_eq!(app.draft.anchor(), None);
        assert_eq!(app.diff_pane.scroll_offsets().1, scroll_before);
    }

    #[test]
    fn saves_new_comments_and_edits_existing_comments() {
        let mut app = app();
        let original_count = app.session.comments().len();
        let anchor = target(&app.session, FileId(1), 2);
        app.draft.start_new(anchor);
        app.draft.replace_body("  add a regression test  ");
        dispatch(&mut app, Message::SaveDraft);
        assert_eq!(app.session.comments().len(), original_count + 1);
        assert_eq!(
            app.session.comments().last().expect("new comment").body,
            "add a regression test"
        );

        let id = app.session.comments()[0].id;
        assert!(app.edit_comment(id));
        app.draft.replace_body("updated review");
        dispatch(&mut app, Message::SaveDraft);
        assert_eq!(app.session.comments()[0].body, "updated review");
        assert_eq!(app.diff_pane.focused_comment(), Some(id));
    }

    #[test]
    fn entering_edit_mode_does_not_report_the_draft_as_pinned() {
        let mut app = app();
        let id = app.session.comments()[0].id;
        assert!(app.edit_comment(id));
        assert_eq!(app.draft.editing_comment(), Some(id));
        assert!(app.toast.message().is_none());
    }

    #[test]
    fn jump_selects_the_anchor_file_and_scrolls_to_the_comment() {
        let mut app = app();
        let comment = app.session.comments()[0].clone();
        app.diff_pane.set_viewport_height(250.0);
        app.session.select_file(FileId(2));
        dispatch(&mut app, Message::JumpToComment(comment.id));
        assert_eq!(app.session.selected_file_id(), Some(comment.anchor.file_id));
        assert_eq!(app.diff_pane.focused_comment(), Some(comment.id));
        assert!(app.diff_pane.scroll_offsets().1 >= 0.0);
    }

    #[test]
    fn delete_clears_edit_and_focus_state() {
        let mut app = app();
        let comment = app.session.comments()[0].clone();
        assert!(app.edit_comment(comment.id));
        app.confirm_delete = Some(comment.id);
        dispatch(&mut app, Message::DeleteComment(comment.id));
        assert!(
            !app.session
                .comments()
                .iter()
                .any(|item| item.id == comment.id)
        );
        assert_eq!(app.draft.editing_comment(), None);
        assert_eq!(app.diff_pane.focused_comment(), None);
        assert_eq!(app.draft.anchor(), None);
    }

    #[test]
    fn scroll_events_are_clamped_to_diff_bounds() {
        let mut app = app();
        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Scroll {
                x: 1_000_000.0,
                y: 1_000_000.0,
                viewport_height: 300.0,
                viewport_width: 500.0,
            }),
        );
        let selected_file = app.session.selected_file_id().expect("selected file id");
        let file = app.session.selected_file().expect("selected file");
        let metrics = app
            .diff_pane
            .metrics(selected_file)
            .expect("selected file metrics");
        assert_eq!(
            app.diff_pane.scroll_offsets().1,
            diff_view::max_scroll_y(file, 300.0)
        );
        assert_eq!(
            app.diff_pane.scroll_offsets().0,
            diff_view::max_scroll_x(metrics, 500.0)
        );

        dispatch(
            &mut app,
            Message::Diff(DiffEvent::Scroll {
                x: -1_000_000.0,
                y: -1_000_000.0,
                viewport_height: 300.0,
                viewport_width: 500.0,
            }),
        );
        assert_eq!(app.diff_pane.scroll_offsets(), (0.0, 0.0));
    }

    #[test]
    fn viewed_stale_and_filter_messages_update_state() {
        let mut app = app();
        let comments_before = app.session.comments().len();
        dispatch(&mut app, Message::FileFilterChanged("markdown".into()));
        dispatch(&mut app, Message::ToggleViewedCurrent);
        dispatch(&mut app, Message::ToggleStale);
        assert_eq!(app.file_filter, "markdown");
        assert!(
            app.session
                .selected_file_id()
                .is_some_and(|id| app.session.is_viewed(id))
        );
        assert!(app.session.is_snapshot_stale());

        dispatch(&mut app, Message::ToggleStale);
        assert!(!app.session.is_snapshot_stale());
        assert_eq!(app.session.comments().len(), comments_before);
        assert!(
            app.session
                .selected_file_id()
                .is_some_and(|id| app.diff_pane.metrics(id).is_some())
        );
    }
}
