use iced::widget::{button, container, scrollable, text_editor, text_input};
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

pub(super) fn badge_style(color: Color) -> container::Style {
    container::Style {
        text_color: None,
        background: Some(Background::Color(color.scale_alpha(0.14))),
        border: Border {
            color: color.scale_alpha(0.5),
            width: 1.0,
            radius: 5.0.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

pub(super) fn status_color(status: FileStatus) -> Color {
    match status {
        FileStatus::Added => SUCCESS,
        FileStatus::Modified => WARNING,
        FileStatus::Deleted => DANGER,
    }
}

pub(super) fn panel_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

pub(super) fn canvas_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(CANVAS)),
        ..container::Style::default()
    }
}

pub(super) fn surface_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..container::Style::default()
    }
}

pub(super) fn logo_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ACCENT)),
        border: Border {
            radius: 7.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

pub(super) fn accent_card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        border: Border {
            color: ACCENT,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    }
}

pub(super) fn accent_soft_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ACCENT_SOFT)),
        border: Border {
            radius: 7.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

pub(super) fn warning_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(60, 44, 28))),
        border: Border {
            color: WARNING,
            width: 1.0,
            radius: 7.0.into(),
        },
        ..container::Style::default()
    }
}

pub(super) fn toast_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        border: Border {
            color: ACCENT,
            width: 1.0,
            radius: 7.0.into(),
        },
        shadow: Shadow {
            color: Color::BLACK.scale_alpha(0.45),
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
        ..container::Style::default()
    }
}

pub(super) fn comment_card_style(focused: bool) -> container::Style {
    container::Style {
        background: Some(Background::Color(if focused {
            ACCENT_SOFT
        } else {
            SURFACE
        })),
        border: Border {
            color: if focused { ACCENT } else { BORDER },
            width: 1.0,
            radius: 7.0.into(),
        },
        ..container::Style::default()
    }
}

pub(super) fn accent_button(_theme: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered => Color::from_rgb8(111, 159, 255),
        button::Status::Pressed => Color::from_rgb8(75, 126, 230),
        button::Status::Disabled => ACCENT.scale_alpha(0.35),
        button::Status::Active => ACCENT,
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: if matches!(status, button::Status::Disabled) {
            MUTED
        } else {
            Color::WHITE
        },
        border: Border {
            radius: 6.0.into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

pub(super) fn subtle_button(_theme: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => SURFACE_HOVER,
        button::Status::Disabled => SURFACE.scale_alpha(0.45),
        button::Status::Active => SURFACE,
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: if matches!(status, button::Status::Disabled) {
            MUTED.scale_alpha(0.6)
        } else {
            FOREGROUND
        },
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 6.0.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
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
    button::Style {
        background: Some(Background::Color(background)),
        text_color: FOREGROUND,
        border: Border {
            color: if selected { ACCENT } else { Color::TRANSPARENT },
            width: 1.0,
            radius: 7.0.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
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
    style.border = Border {
        color: if matches!(status, text_input::Status::Focused { .. }) {
            ACCENT
        } else {
            BORDER
        },
        width: 1.0,
        radius: 6.0.into(),
    };
    style.placeholder = MUTED;
    style.value = FOREGROUND;
    style.selection = ACCENT_SOFT;
    style
}

pub(super) fn editor_style(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let mut style = text_editor::default(theme, status);
    style.background = Background::Color(Color::from_rgb8(18, 22, 28));
    style.border = Border {
        color: if matches!(status, text_editor::Status::Focused { .. }) {
            ACCENT
        } else {
            BORDER
        },
        width: 1.0,
        radius: 6.0.into(),
    };
    style.placeholder = MUTED;
    style.value = FOREGROUND;
    style.selection = ACCENT_SOFT;
    style
}

pub(super) fn dark_scroll_style(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let mut style = scrollable::default(theme, status);
    style.container.background = Some(Background::Color(Color::from_rgb8(12, 15, 20)));
    style.container.border = Border {
        color: BORDER,
        width: 1.0,
        radius: 7.0.into(),
    };
    style
}
