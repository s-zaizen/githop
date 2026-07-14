use iced::widget::{button, container, pick_list, scrollable, text_editor, text_input};
use iced::{Background, Border, Color, Shadow, Theme};

use crate::model::FileStatus;

pub(super) const CANVAS: Color = Color::from_rgb8(15, 18, 23);
pub(super) const PANEL: Color = Color::from_rgb8(20, 24, 30);
pub(super) const SURFACE: Color = Color::from_rgb8(25, 30, 38);
pub(super) const SURFACE_HOVER: Color = Color::from_rgb8(31, 38, 48);
pub(super) const BORDER: Color = Color::from_rgb8(47, 55, 67);
pub(super) const MUTED: Color = Color::from_rgb8(145, 156, 171);
pub(super) const FOREGROUND: Color = Color::from_rgb8(226, 230, 236);
pub(super) const ACCENT: Color = Color::from_rgb8(92, 145, 255);
pub(super) const ACCENT_SOFT: Color = Color::from_rgb8(31, 50, 83);
pub(super) const SUCCESS: Color = Color::from_rgb8(77, 190, 127);
pub(super) const DANGER: Color = Color::from_rgb8(238, 112, 130);
pub(super) const WARNING: Color = Color::from_rgb8(238, 181, 86);
pub(super) const COMMENT: Color = Color::from_rgb8(176, 133, 255);

pub(super) const BUTTON_PADDING: [u16; 2] = [6, 9];
pub(super) const PRIMARY_BUTTON_PADDING: [u16; 2] = [6, 10];
pub(super) const TEXT_BUTTON_PADDING: [u16; 2] = [5, 7];
pub(super) const ICON_BUTTON_SIZE: f32 = 28.0;

fn border(color: Color, width: f32, radius: f32) -> Border {
    Border {
        color,
        width,
        radius: radius.into(),
    }
}

fn box_style(background: Color, border: Border) -> container::Style {
    container::Style {
        background: Some(Background::Color(background)),
        border,
        ..container::Style::default()
    }
}

fn button_style(background: Color, text_color: Color, border: Border) -> button::Style {
    button::Style {
        background: Some(Background::Color(background)),
        text_color,
        border,
        shadow: Shadow::default(),
        snap: false,
    }
}

fn control_border(focused: bool) -> Border {
    border(if focused { ACCENT } else { BORDER }, 1.0, 6.0)
}

pub(super) fn badge_style(color: Color) -> container::Style {
    box_style(
        color.scale_alpha(0.14),
        border(color.scale_alpha(0.5), 1.0, 5.0),
    )
}

pub(super) fn status_color(status: FileStatus) -> Color {
    match status {
        FileStatus::Added => SUCCESS,
        FileStatus::Modified => WARNING,
        FileStatus::Deleted => DANGER,
    }
}

pub(super) fn panel_style(_theme: &Theme) -> container::Style {
    box_style(PANEL, border(BORDER, 1.0, 0.0))
}

pub(super) fn canvas_style(_theme: &Theme) -> container::Style {
    box_style(CANVAS, Border::default())
}

pub(super) fn surface_style(_theme: &Theme) -> container::Style {
    box_style(SURFACE, border(BORDER, 1.0, 6.0))
}

pub(super) fn logo_style(_theme: &Theme) -> container::Style {
    box_style(ACCENT, border(Color::TRANSPARENT, 0.0, 7.0))
}

pub(super) fn accent_card_style(_theme: &Theme) -> container::Style {
    box_style(SURFACE, border(ACCENT, 1.0, 8.0))
}

pub(super) fn accent_soft_style(_theme: &Theme) -> container::Style {
    box_style(ACCENT_SOFT, border(Color::TRANSPARENT, 0.0, 7.0))
}

pub(super) fn warning_style(_theme: &Theme) -> container::Style {
    box_style(Color::from_rgb8(60, 44, 28), border(WARNING, 1.0, 7.0))
}

pub(super) fn toast_style(_theme: &Theme) -> container::Style {
    container::Style {
        shadow: Shadow {
            color: Color::BLACK.scale_alpha(0.45),
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
        ..box_style(SURFACE, border(ACCENT, 1.0, 7.0))
    }
}

pub(super) fn comment_card_style(focused: bool) -> container::Style {
    box_style(
        if focused { ACCENT_SOFT } else { SURFACE },
        border(if focused { ACCENT } else { BORDER }, 1.0, 7.0),
    )
}

pub(super) fn accent_button(_theme: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered => Color::from_rgb8(111, 159, 255),
        button::Status::Pressed => Color::from_rgb8(75, 126, 230),
        button::Status::Disabled => ACCENT.scale_alpha(0.35),
        button::Status::Active => ACCENT,
    };
    let text = if matches!(status, button::Status::Disabled) {
        MUTED
    } else {
        Color::WHITE
    };
    button_style(background, text, border(Color::TRANSPARENT, 0.0, 6.0))
}

pub(super) fn subtle_button(_theme: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => SURFACE_HOVER,
        button::Status::Disabled => SURFACE.scale_alpha(0.45),
        button::Status::Active => SURFACE,
    };
    let text = if matches!(status, button::Status::Disabled) {
        MUTED.scale_alpha(0.82)
    } else {
        FOREGROUND
    };
    button_style(background, text, border(BORDER, 1.0, 6.0))
}

pub(super) fn toggle_button_style(
    theme: &Theme,
    status: button::Status,
    selected: bool,
) -> button::Style {
    let mut style = subtle_button(theme, status);
    if selected {
        let background = match status {
            button::Status::Hovered => Color::from_rgb8(38, 59, 96),
            button::Status::Pressed => Color::from_rgb8(26, 43, 72),
            button::Status::Disabled | button::Status::Active => ACCENT_SOFT,
        };
        style.background = Some(Background::Color(background));
        style.border = border(ACCENT, 1.0, 6.0);
    }
    style
}

pub(super) fn file_button_style(
    _theme: &Theme,
    status: button::Status,
    selected: bool,
) -> button::Style {
    let background = if selected {
        ACCENT_SOFT
    } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        SURFACE_HOVER
    } else {
        Color::TRANSPARENT
    };
    button_style(
        background,
        FOREGROUND,
        border(if selected { ACCENT } else { Color::TRANSPARENT }, 1.0, 7.0),
    )
}

pub(super) fn tab_button_style(
    theme: &Theme,
    status: button::Status,
    selected: bool,
) -> button::Style {
    if selected {
        accent_button(theme, status)
    } else {
        subtle_button(theme, status)
    }
}

pub(super) fn input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = text_input::default(theme, status);
    style.background = Background::Color(SURFACE);
    style.border = control_border(matches!(status, text_input::Status::Focused { .. }));
    style.placeholder = MUTED;
    style.value = FOREGROUND;
    style.selection = ACCENT_SOFT;
    style
}

pub(super) fn comparison_picker_style(
    _theme: &Theme,
    status: pick_list::Status,
) -> pick_list::Style {
    pick_list::Style {
        text_color: FOREGROUND,
        placeholder_color: MUTED,
        handle_color: MUTED,
        background: Background::Color(if matches!(status, pick_list::Status::Active) {
            SURFACE
        } else {
            SURFACE_HOVER
        }),
        border: border(
            if matches!(status, pick_list::Status::Active) {
                BORDER
            } else {
                ACCENT
            },
            1.0,
            6.0,
        ),
    }
}

pub(super) fn editor_style(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let mut style = text_editor::default(theme, status);
    style.background = Background::Color(Color::from_rgb8(18, 22, 28));
    style.border = control_border(matches!(status, text_editor::Status::Focused { .. }));
    style.placeholder = MUTED;
    style.value = FOREGROUND;
    style.selection = ACCENT_SOFT;
    style
}

pub(super) fn dark_scroll_style(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let mut style = scrollable::default(theme, status);
    style.container.background = Some(Background::Color(Color::from_rgb8(12, 15, 20)));
    style.container.border = border(BORDER, 1.0, 7.0);
    style
}
