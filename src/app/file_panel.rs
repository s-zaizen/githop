use iced::widget::{Space, button, column, container, row, rule, scrollable, text, text_input};
use iced::{Alignment, Element, Length};

use super::Message;
use super::components::{badge, comment_count_label, elided_label, empty_state};
use super::theme::{
    COMMENT, DANGER, FOREGROUND, MUTED, SUCCESS, WARNING, file_button_style, input_style,
    panel_style, status_color, subtle_button, toggle_button_style,
};
use crate::model::{DiffFile, FileId, RepoPath};
use crate::review_session::ReviewSession;

pub(super) const FILTER_ID: &str = "file-filter";
pub(super) const FILE_LIST_ID: &str = "changed-files-list";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FileNavigation {
    Ordered(Vec<FileId>),
    NoPathMatches,
    AllMatchingViewed,
}

#[derive(Debug)]
struct FileProjection<'a> {
    files: Vec<&'a DiffFile>,
    path_matches: usize,
    hidden_by_filter: usize,
}

impl FileProjection<'_> {
    fn visible_file_ids(&self) -> Vec<FileId> {
        self.files.iter().map(|file| file.id).collect()
    }
}

/// Owns the changed-file search and viewed-file visibility preference.
#[derive(Default)]
pub(super) struct ChangedFilesPanel {
    filter: String,
    hide_viewed: bool,
}

impl ChangedFilesPanel {
    pub(super) fn set_filter(&mut self, value: String) {
        self.filter = value;
    }

    pub(super) fn clear_search(&mut self) {
        self.filter.clear();
    }

    pub(super) fn has_filter(&self) -> bool {
        !self.filter.is_empty()
    }

    pub(super) fn set_hide_viewed(&mut self, hide_viewed: bool) {
        self.hide_viewed = hide_viewed;
    }

    pub(super) fn navigation(&self, session: &ReviewSession) -> FileNavigation {
        let projection = self.project(session);
        let order = projection.visible_file_ids();
        if !order.is_empty() {
            FileNavigation::Ordered(order)
        } else if projection.path_matches == 0 {
            FileNavigation::NoPathMatches
        } else {
            FileNavigation::AllMatchingViewed
        }
    }

    #[cfg(test)]
    pub(super) fn filter(&self) -> &str {
        &self.filter
    }

    #[cfg(test)]
    pub(super) fn hide_viewed(&self) -> bool {
        self.hide_viewed
    }

    fn project<'a>(&self, session: &'a ReviewSession) -> FileProjection<'a> {
        let filter = self.filter.to_lowercase();
        let mut matching: Vec<_> = session
            .snapshot()
            .files
            .iter()
            .filter(|file| {
                filter.is_empty() || file.display_path().to_lowercase().contains(&filter)
            })
            .collect();
        let path_matches = matching.len();
        if self.hide_viewed {
            matching.retain(|file| !session.is_viewed(file.id));
        }
        matching.sort_by(|left, right| {
            file_path_bytes(left)
                .cmp(file_path_bytes(right))
                .then_with(|| left.id.cmp(&right.id))
        });
        let visible_files = matching.len();
        FileProjection {
            files: matching,
            path_matches,
            hidden_by_filter: session.snapshot().files.len().saturating_sub(visible_files),
        }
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
        let viewed_progress = viewed_progress(viewed_count, file_count, compact_labels);
        let additions: usize = snapshot.files.iter().map(|file| file.additions).sum();
        let deletions: usize = snapshot.files.iter().map(|file| file.deletions).sum();
        let projection = self.project(session);
        let hidden_count = projection.hidden_by_filter;

        let controls = (file_count > 0).then(|| {
            column![
                text_input("Search changed files…", &self.filter)
                    .id(FILTER_ID)
                    .on_input(Message::FileFilterChanged)
                    .padding([7, 8])
                    .size(12)
                    .style(input_style),
                row![
                    button(
                        text(if self.hide_viewed {
                            "✓ Hide viewed"
                        } else {
                            "Hide viewed"
                        })
                        .size(12)
                    )
                    .padding([6, 8])
                    .style(move |theme, status| {
                        toggle_button_style(theme, status, self.hide_viewed)
                    })
                    .on_press(Message::FileHideViewedChanged(!self.hide_viewed)),
                    Space::new().width(Length::Fill),
                    (hidden_count > 0).then(|| text(format!("{hidden_count} hidden"))
                        .size(10)
                        .color(WARNING)),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(6)
        });

        let heading = column![
            row![
                text("Changed files").size(14).color(FOREGROUND),
                badge(file_count.to_string(), MUTED),
                Space::new().width(Length::Fill),
                text(viewed_progress).size(11).color(MUTED),
            ]
            .align_y(Alignment::Center)
            .spacing(6),
            row![
                text(format!("+{additions}")).size(10).color(SUCCESS),
                text(format!("−{deletions}")).size(10).color(DANGER),
                text(comment_count_label(session.comments().len()))
                    .size(10)
                    .color(MUTED),
            ]
            .spacing(8),
            controls,
        ]
        .spacing(7);

        let files: Element<'_, Message> = if snapshot.files.is_empty() {
            empty_state("No changed files", "The selected comparison has no diff.")
        } else if projection.files.is_empty() {
            no_visible_files(self.has_filter(), projection.path_matches)
        } else {
            let mut list = column![].spacing(4);
            for file in projection.files {
                list = list.push(file_row(
                    session,
                    file,
                    draft_file == Some(file.id),
                    path_columns,
                ));
            }
            scrollable(list)
                .id(FILE_LIST_ID)
                .height(Length::Fill)
                .width(Length::Fill)
                .into()
        };

        container(column![heading, rule::horizontal(1), files].spacing(9))
            .width(width)
            .height(Length::Fill)
            .padding(8)
            .style(panel_style)
            .into()
    }
}

fn file_path(file: &DiffFile) -> Option<&RepoPath> {
    file.new_path.as_ref().or(file.old_path.as_ref())
}

fn file_path_bytes(file: &DiffFile) -> &[u8] {
    file_path(file).map_or(&[], RepoPath::as_bytes)
}

fn no_visible_files(has_filter: bool, path_matches: usize) -> Element<'static, Message> {
    if path_matches == 0 {
        column![
            empty_state("No matching files", "Try another path or clear the search."),
            button("Clear search")
                .style(subtle_button)
                .on_press(Message::FileFilterChanged(String::new())),
        ]
        .spacing(10)
        .into()
    } else {
        let (title, description) = if has_filter {
            (
                "All matching files are viewed",
                "Show viewed files to revisit these matches.",
            )
        } else {
            ("All files are viewed", "Show viewed files to revisit them.")
        };
        column![
            empty_state(title, description),
            button("Show viewed")
                .style(subtle_button)
                .on_press(Message::FileHideViewedChanged(false)),
        ]
        .spacing(10)
        .into()
    }
}

fn viewed_progress(viewed: usize, total: usize, compact: bool) -> String {
    if compact {
        format!("✓ {viewed}")
    } else {
        format!("Viewed {viewed}/{total}")
    }
}

fn file_row<'a>(
    session: &'a ReviewSession,
    file: &'a DiffFile,
    has_draft: bool,
    path_columns: usize,
) -> Element<'a, Message> {
    let selected = session.selected_file_id() == Some(file.id);
    let viewed = session.is_viewed(file.id);
    let comments = session.comment_count_for(file.id);
    let path = elided_label(file.display_path(), path_columns, 12.0);

    let meta = row![
        text(format!("+{}", file.additions)).size(10).color(SUCCESS),
        text(format!("−{}", file.deletions)).size(10).color(DANGER),
        (comments > 0).then(|| text(format!("C{comments}")).size(10).color(COMMENT)),
        has_draft.then(|| text("●").size(10).color(COMMENT)),
        viewed.then(|| text("✓").size(10).color(SUCCESS)),
    ]
    .spacing(7);

    let content = row![
        badge(file.status.badge(), status_color(file.status)),
        column![path, meta,].spacing(4).width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .spacing(8);

    button(content)
        .width(Length::Fill)
        .padding([7, 8])
        .style(move |theme, status| file_button_style(theme, status, selected))
        .on_press(Message::SelectFile(file.id))
        .into()
}

#[cfg(test)]
mod tests;
