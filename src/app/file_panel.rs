use iced::widget::{Space, button, column, container, row, rule, scrollable, text, text_input};
use iced::{Alignment, Element, Length};

use super::Message;
use super::components::{badge, comment_count_label, empty_state, path_label};
use super::theme::{
    COMMENT, DANGER, FOREGROUND, MUTED, SUCCESS, file_button_style, input_style, panel_style,
    status_color, subtle_button,
};
use crate::model::{DiffFile, FileId};
use crate::review_session::ReviewSession;

pub(super) const FILTER_ID: &str = "file-filter";

/// Owns the changed-file filter and renders the changed-files pane.
#[derive(Default)]
pub(super) struct ChangedFilesPanel {
    filter: String,
}

impl ChangedFilesPanel {
    pub(super) fn set_filter(&mut self, value: String) {
        self.filter = value;
    }

    #[cfg(test)]
    pub(super) fn filter(&self) -> &str {
        &self.filter
    }

    pub(super) fn view<'a>(
        &'a self,
        session: &'a ReviewSession,
        draft_file: Option<FileId>,
        width: f32,
        compact_labels: bool,
        path_columns: usize,
    ) -> Element<'a, Message> {
        let snapshot = session.snapshot();
        let review = session.review();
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
                text(comment_count_label(session.comments().len()))
                    .size(11)
                    .color(MUTED),
            ]
            .spacing(9),
            text_input("Search changed files…", &self.filter)
                .id(FILTER_ID)
                .on_input(Message::FileFilterChanged)
                .padding([8, 10])
                .size(13)
                .style(input_style),
        ]
        .spacing(8);

        let filter = self.filter.to_lowercase();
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
                list = list.push(file_row(
                    session,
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
}

fn file_row<'a>(
    session: &'a ReviewSession,
    file: &'a DiffFile,
    has_draft: bool,
    compact_labels: bool,
    path_columns: usize,
) -> Element<'a, Message> {
    let selected = session.selected_file_id() == Some(file.id);
    let viewed = session.is_viewed(file.id);
    let comments = session.comment_count_for(file.id);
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
