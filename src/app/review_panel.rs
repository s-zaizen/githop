use iced::keyboard::{self, key};
use iced::widget::{Space, button, column, container, row, scrollable, text, text_editor};
use iced::{Alignment, Element, Length};

use super::Message;
use super::components::{badge, comment_count_label, empty_state};
use super::diff_pane::DiffPaneState;
use super::theme::{
    ACCENT, COMMENT, DANGER, FOREGROUND, MUTED, SUCCESS, WARNING, accent_button, accent_card_style,
    accent_soft_style, comment_card_style, dark_scroll_style, editor_style, panel_style,
    subtle_button, tab_button_style, warning_style,
};
use crate::draft_editor::{ActiveDraftView, DraftEditor};
use crate::markdown::MarkdownExporter;
use crate::model::{CommentId, LineRange, ReviewComment};
use crate::review_session::ReviewSession;
use crate::typography::CODE_FONT;

pub(super) const COMMENT_EDITOR_ID: &str = "comment-editor";
pub(super) const COMMENTS_SCROLL_ID: &str = "review-comments";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReviewTab {
    Comments,
    Export,
}

/// Owns the review pane's visibility, active tab, and delete-confirmation state.
pub(super) struct ReviewPanelState {
    open: bool,
    tab: ReviewTab,
    pending_delete: Option<CommentId>,
}

impl Default for ReviewPanelState {
    fn default() -> Self {
        Self {
            open: true,
            tab: ReviewTab::Comments,
            pending_delete: None,
        }
    }
}

impl ReviewPanelState {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn open_comments(&mut self) {
        self.open = true;
        self.tab = ReviewTab::Comments;
    }

    pub(super) fn open_export(&mut self) {
        self.open = true;
        self.tab = ReviewTab::Export;
    }

    /// Returns `false` when a dirty draft keeps the pane open.
    pub(super) fn try_close(&mut self, has_dirty_draft: bool) -> bool {
        if has_dirty_draft {
            false
        } else {
            self.open = false;
            true
        }
    }

    pub(super) fn request_delete(&mut self, id: CommentId) {
        self.pending_delete = Some(id);
    }

    pub(super) fn clear_delete(&mut self) {
        self.pending_delete = None;
    }

    #[cfg(test)]
    pub(super) fn pending_delete(&self) -> Option<CommentId> {
        self.pending_delete
    }

    pub(super) fn view<'a>(
        &'a self,
        width: f32,
        session: &'a ReviewSession,
        draft_editor: &'a DraftEditor,
        diff_pane: &'a DiffPaneState,
        exporter: &'a MarkdownExporter,
    ) -> Element<'a, Message> {
        let draft = draft_editor.active_view();
        let has_dirty_draft = draft.as_ref().is_some_and(|draft| draft.is_dirty);
        let close = button(text("×").size(15))
            .padding([6, 8])
            .style(button::text)
            .on_press_maybe((!has_dirty_draft).then_some(Message::CloseReview));
        let header = row![
            text("Review").size(15).color(FOREGROUND),
            has_dirty_draft.then(|| badge("Draft", COMMENT)),
            Space::new().width(Length::Fill),
            close,
        ]
        .align_y(Alignment::Center)
        .spacing(7);

        let active_tab = self.tab;
        let tabs = row![
            button(text(format!("Comments  {}", session.comments().len())))
                .width(Length::Fill)
                .padding([7, 8])
                .style(move |theme, status| {
                    tab_button_style(theme, status, active_tab == ReviewTab::Comments)
                })
                .on_press(Message::OpenComments),
            button("AI Prompt")
                .width(Length::Fill)
                .padding([7, 8])
                .style(move |theme, status| {
                    tab_button_style(theme, status, active_tab == ReviewTab::Export)
                })
                .on_press(Message::OpenExport),
        ]
        .spacing(5);

        let content = match self.tab {
            ReviewTab::Comments => self.comments_panel(session, draft, diff_pane),
            ReviewTab::Export => self.export_panel(session, has_dirty_draft, exporter),
        };

        container(column![header, tabs, content].spacing(8))
            .width(width)
            .height(Length::Fill)
            .padding(8)
            .style(panel_style)
            .into()
    }

    fn comments_panel<'a>(
        &'a self,
        session: &'a ReviewSession,
        active_draft: Option<ActiveDraftView<'a>>,
        diff_pane: &'a DiffPaneState,
    ) -> Element<'a, Message> {
        let can_comment = session
            .selected_file()
            .is_some_and(crate::model::DiffFile::has_selectable_rows);
        let editing_comment = active_draft
            .as_ref()
            .and_then(|draft| draft.editing_comment);
        let draft: Element<'_, Message> = if let Some(active) = active_draft {
            let editing_label = active.editing_comment.map_or_else(
                || "NEW COMMENT".to_owned(),
                |id| format!("EDIT C{:03}", id.0),
            );
            let helper = if active.is_dirty {
                "Selecting new lines will discard this unsaved draft."
            } else if active.anchor.start == active.anchor.end {
                "Click another line to replace this selection, or drag for a range."
            } else {
                "Drag a new range to replace this selection."
            };
            let helper_color = if active.is_dirty { WARNING } else { MUTED };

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
                    text(anchor_label(session, active.anchor))
                        .font(CODE_FONT)
                        .size(10)
                        .color(MUTED),
                    text(helper).size(10).color(helper_color),
                    text_editor(active.content)
                        .id(COMMENT_EDITOR_ID)
                        .placeholder("What should the AI change or verify?")
                        .height(108)
                        .padding(8)
                        .size(13)
                        .on_action(Message::DraftAction)
                        .key_binding(draft_key_binding)
                        .style(editor_style),
                    row![
                        button("Cancel")
                            .padding([5, 8])
                            .style(subtle_button)
                            .on_press(Message::CancelDraft),
                        text("⌘/Ctrl + Enter").size(10).color(MUTED),
                        Space::new().width(Length::Fill),
                        button(if active.editing_comment.is_some() {
                            "Save changes"
                        } else {
                            "Add comment"
                        })
                        .padding([6, 10])
                        .style(accent_button)
                        .on_press_maybe(active.can_save.then_some(Message::SaveDraft)),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(7),
                ]
                .spacing(6),
            )
            .padding(9)
            .style(accent_card_style)
            .into()
        } else if can_comment {
            container(
                column![
                    text("Comment on the diff").size(13).color(FOREGROUND),
                    text("Click any diff line for one line, or drag it for a range.")
                        .size(10)
                        .color(MUTED),
                ]
                .spacing(4),
            )
            .padding(8)
            .style(accent_soft_style)
            .into()
        } else {
            container(
                column![
                    text("Preview-only change").size(13).color(FOREGROUND),
                    text("Line comments are unavailable; mark the file Viewed when reviewed.")
                        .size(10)
                        .color(MUTED),
                ]
                .spacing(4),
            )
            .padding(8)
            .style(accent_soft_style)
            .into()
        };

        let saved_heading = row![
            text("Saved comments").size(13).color(FOREGROUND),
            badge(session.comments().len().to_string(), MUTED),
        ]
        .spacing(7)
        .align_y(Alignment::Center);

        let saved: Element<'_, Message> = if session.comments().is_empty() {
            if can_comment {
                empty_state(
                    "No comments yet",
                    "Select one or more diff lines to start a review.",
                )
            } else {
                empty_state("No line comments", "This file has no selectable text diff.")
            }
        } else {
            let mut cards = column![].spacing(6);
            for comment in session.comments() {
                cards = cards.push(self.comment_card(session, comment, editing_comment, diff_pane));
            }
            cards.into()
        };

        scrollable(column![draft, saved_heading, saved].spacing(8))
            .id(COMMENTS_SCROLL_ID)
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    }

    fn comment_card<'a>(
        &'a self,
        session: &'a ReviewSession,
        comment: &'a ReviewComment,
        editing_comment: Option<CommentId>,
        diff_pane: &'a DiffPaneState,
    ) -> Element<'a, Message> {
        let focused = diff_pane.focused_comment() == Some(comment.id);
        let editing = editing_comment == Some(comment.id);
        let delete_controls: Element<'_, Message> = if self.pending_delete == Some(comment.id) {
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
                    text(anchor_label(session, comment.anchor))
                        .font(CODE_FONT)
                        .size(10)
                        .color(MUTED),
                )
                .padding(0)
                .style(button::text)
                .on_press(Message::JumpToComment(comment.id)),
                text(&comment.body).size(12).color(FOREGROUND),
                delete_controls,
            ]
            .spacing(5),
        )
        .padding(8)
        .style(move |_theme| comment_card_style(focused))
        .into()
    }

    fn export_panel<'a>(
        &'a self,
        session: &'a ReviewSession,
        has_dirty_draft: bool,
        exporter: &'a MarkdownExporter,
    ) -> Element<'a, Message> {
        let markdown = exporter.render(
            session.snapshot(),
            session.review(),
            session.is_snapshot_stale(),
        );
        let has_comments = !session.comments().is_empty();
        let can_copy = has_comments && !has_dirty_draft;
        let file_count = session
            .snapshot()
            .files
            .iter()
            .filter(|file| session.comment_count_for(file.id) > 0)
            .count();
        let outdated = session
            .comments()
            .iter()
            .filter(|comment| {
                session
                    .file(comment.anchor.file_id)
                    .and_then(|file| file.normalized_bounds(comment.anchor))
                    .is_none()
            })
            .count();

        let warning = has_dirty_draft.then(|| {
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
            .padding(8)
            .style(warning_style)
        });

        let snapshot_badge = if session.is_snapshot_stale() {
            badge("Refresh recommended", WARNING)
        } else {
            badge("Fixed snapshot", SUCCESS)
        };
        let actions = row![
            button("Copy AI Prompt")
                .padding([7, 10])
                .style(accent_button)
                .on_press_maybe(can_copy.then_some(Message::CopyMarkdown)),
            Space::new().width(Length::Fill),
            snapshot_badge,
        ]
        .align_y(Alignment::Center);

        let stats = row![
            text(comment_count_label(session.comments().len()))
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
        .spacing(7);

        let preview: Element<'_, Message> = if has_comments {
            let content =
                container(text(markdown).font(CODE_FONT).size(11).color(FOREGROUND)).padding(8);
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
            .spacing(8)
            .height(Length::Fill)
            .into()
    }
}

fn anchor_label(session: &ReviewSession, anchor: LineRange) -> String {
    let Some(file) = session.file(anchor.file_id) else {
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

fn line_span_label(side: &str, (start, end): (u32, u32)) -> String {
    if start == end {
        format!("{side} line {start}")
    } else {
        format!("{side} lines {start}-{end}")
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

#[cfg(test)]
mod tests;
