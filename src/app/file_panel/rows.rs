use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Element, Length};

use super::super::Message;
use super::super::components::{badge, elided_label_with_tooltip, owned_label_with_tooltip};
use super::super::theme::{COMMENT, DANGER, MUTED, SUCCESS, file_button_style, status_color};
use crate::model::{DiffFile, RepoPath};
use crate::review_session::ReviewSession;

const FILE_INDENT: f32 = 4.0;
const GROUP_HEADER_EXTRA_COLUMNS: usize = 5;
const FILE_LABEL_SIZE: f32 = 12.0;
const FILE_META_SIZE: f32 = 10.0;

pub(super) fn directory_group(path: RepoPath, path_columns: usize) -> Element<'static, Message> {
    let full_path = path.display().to_owned();
    let directory_label = owned_label_with_tooltip(
        &full_path,
        full_path.clone(),
        path_columns
            .saturating_add(GROUP_HEADER_EXTRA_COLUMNS)
            .max(6),
        FILE_LABEL_SIZE,
        MUTED,
    );
    let content = row![directory_label, Space::new().width(Length::Fill),]
        .align_y(Alignment::Center)
        .spacing(6);

    container(content)
        .width(Length::Fill)
        .padding([6, 8])
        .into()
}

pub(super) fn file_row<'a>(
    session: &'a ReviewSession,
    file: &'a DiffFile,
    label: &str,
    has_draft: bool,
    path_columns: usize,
) -> Element<'a, Message> {
    let selected = session.selected_file_id() == Some(file.id);
    let viewed = session.is_viewed(file.id);
    let comments = session.comment_count_for(file.id);
    let reserved_columns = 5;
    let available_columns = path_columns.saturating_sub(reserved_columns).max(6);
    let path = elided_label_with_tooltip(
        label,
        file.display_path(),
        available_columns,
        FILE_LABEL_SIZE,
    );
    let meta = row![
        text(format!("+{}", file.additions))
            .size(FILE_META_SIZE)
            .color(SUCCESS),
        text(format!("−{}", file.deletions))
            .size(FILE_META_SIZE)
            .color(DANGER),
        (comments > 0).then(|| text(format!("C{comments}"))
            .size(FILE_META_SIZE)
            .color(COMMENT)),
        has_draft.then(|| text("●").size(FILE_META_SIZE).color(COMMENT)),
        viewed.then(|| text("✓").size(FILE_META_SIZE).color(SUCCESS)),
    ]
    .spacing(7);

    let content = row![
        Space::new().width(FILE_INDENT),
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
