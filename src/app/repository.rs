use std::path::{Path, PathBuf};

use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length};

use super::Message;
use super::theme::*;
use crate::backend::ComparisonSelection;
use crate::typography::CODE_FONT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LoadGeneration(u64);

#[derive(Debug, Default)]
pub(super) struct RepositoryLoad {
    next_generation: u64,
    state: LoadState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RepositoryRequest {
    path: PathBuf,
    comparison: ComparisonSelection,
}

impl RepositoryRequest {
    pub(super) fn new(path: PathBuf, comparison: ComparisonSelection) -> Self {
        Self { path, comparison }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn comparison(&self) -> &ComparisonSelection {
        &self.comparison
    }

    pub(super) fn into_parts(self) -> (PathBuf, ComparisonSelection) {
        (self.path, self.comparison)
    }
}

#[derive(Debug, Default)]
enum LoadState {
    #[default]
    Idle,
    Picking {
        generation: LoadGeneration,
    },
    Confirming {
        generation: LoadGeneration,
        request: RepositoryRequest,
    },
    Loading {
        generation: LoadGeneration,
        request: RepositoryRequest,
        replacement_confirmed: bool,
    },
    Failed {
        request: RepositoryRequest,
        message: String,
        replacement_confirmed: bool,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FolderSelection {
    Ignored,
    Cancelled,
    Confirm,
    Load {
        generation: LoadGeneration,
        request: RepositoryRequest,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LoadView<'a> {
    Idle,
    Picking,
    Confirming {
        path: &'a Path,
        comparison: &'a ComparisonSelection,
    },
    Loading {
        path: &'a Path,
    },
    Failed {
        path: &'a Path,
        message: &'a str,
    },
}

impl RepositoryLoad {
    pub(super) fn is_busy(&self) -> bool {
        matches!(
            self.state,
            LoadState::Picking { .. } | LoadState::Confirming { .. } | LoadState::Loading { .. }
        )
    }

    pub(super) fn blocks_workspace(&self) -> bool {
        !matches!(self.state, LoadState::Idle)
    }

    pub(super) fn begin_pick(&mut self) -> LoadGeneration {
        let generation = self.allocate_generation();
        self.state = LoadState::Picking { generation };
        generation
    }

    pub(super) fn folder_selected(
        &mut self,
        generation: LoadGeneration,
        path: Option<PathBuf>,
        needs_confirmation: bool,
    ) -> FolderSelection {
        if !matches!(
            self.state,
            LoadState::Picking {
                generation: current
            } if current == generation
        ) {
            return FolderSelection::Ignored;
        }

        let Some(path) = path else {
            self.state = LoadState::Idle;
            return FolderSelection::Cancelled;
        };

        self.prepare(
            generation,
            RepositoryRequest::new(path, ComparisonSelection::default()),
            needs_confirmation,
        )
    }

    pub(super) fn begin_reload(
        &mut self,
        path: PathBuf,
        comparison: ComparisonSelection,
        needs_confirmation: bool,
    ) -> FolderSelection {
        let generation = self.allocate_generation();
        self.prepare(
            generation,
            RepositoryRequest::new(path, comparison),
            needs_confirmation,
        )
    }

    pub(super) fn confirm(&mut self) -> Option<(LoadGeneration, RepositoryRequest)> {
        let (generation, request) = match &self.state {
            LoadState::Confirming {
                generation,
                request,
            } => (*generation, request.clone()),
            _ => return None,
        };
        self.state = LoadState::Loading {
            generation,
            request: request.clone(),
            replacement_confirmed: true,
        };
        Some((generation, request))
    }

    pub(super) fn cancel(&mut self) {
        if !matches!(self.state, LoadState::Idle) {
            self.state = LoadState::Idle;
        }
    }

    pub(super) fn retry(&mut self, needs_confirmation: bool) -> FolderSelection {
        let (request, replacement_confirmed) = match &self.state {
            LoadState::Failed {
                request,
                replacement_confirmed,
                ..
            } => (request.clone(), *replacement_confirmed),
            _ => return FolderSelection::Ignored,
        };
        let generation = self.allocate_generation();
        if needs_confirmation && !replacement_confirmed {
            self.state = LoadState::Confirming {
                generation,
                request,
            };
            FolderSelection::Confirm
        } else {
            self.state = LoadState::Loading {
                generation,
                request: request.clone(),
                replacement_confirmed,
            };
            FolderSelection::Load {
                generation,
                request,
            }
        }
    }

    pub(super) fn is_current_load(&self, generation: LoadGeneration) -> bool {
        matches!(
            self.state,
            LoadState::Loading {
                generation: current,
                ..
            } if current == generation
        )
    }

    pub(super) fn finish(&mut self, generation: LoadGeneration) -> bool {
        if !self.is_current_load(generation) {
            return false;
        }
        self.state = LoadState::Idle;
        true
    }

    pub(super) fn fail(&mut self, generation: LoadGeneration, message: impl Into<String>) -> bool {
        let (current, request, replacement_confirmed) = match &self.state {
            LoadState::Loading {
                generation,
                request,
                replacement_confirmed,
            } => (*generation, request.clone(), *replacement_confirmed),
            _ => return false,
        };
        if current != generation {
            return false;
        }
        self.state = LoadState::Failed {
            request,
            message: message.into(),
            replacement_confirmed,
        };
        true
    }

    pub(super) fn view(&self) -> LoadView<'_> {
        match &self.state {
            LoadState::Idle => LoadView::Idle,
            LoadState::Picking { .. } => LoadView::Picking,
            LoadState::Confirming { request, .. } => LoadView::Confirming {
                path: request.path(),
                comparison: request.comparison(),
            },
            LoadState::Loading { request, .. } => LoadView::Loading {
                path: request.path(),
            },
            LoadState::Failed {
                request, message, ..
            } => LoadView::Failed {
                path: request.path(),
                message,
            },
        }
    }

    pub(super) fn layer(&self) -> Element<'_, Message> {
        let (notice, centered): (Element<'_, Message>, bool) = match self.view() {
            LoadView::Idle => {
                return container(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into();
            }
            LoadView::Picking => (
                container(
                    column![
                        text("Choose a repository folder")
                            .size(14)
                            .color(FOREGROUND),
                        text("Waiting for the system folder dialog…")
                            .size(11)
                            .color(MUTED),
                    ]
                    .spacing(5),
                )
                .padding([11, 14])
                .style(surface_style)
                .into(),
                false,
            ),
            LoadView::Loading { path } => (
                container(
                    row![
                        column![
                            text("Loading repository…").size(14).color(FOREGROUND),
                            repository_path(path, 34.0),
                        ]
                        .spacing(5),
                        Space::new().width(Length::Fill),
                        button("Cancel")
                            .padding([5, 9])
                            .style(subtle_button)
                            .on_press(Message::CancelRepositoryLoad),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(12),
                )
                .padding([11, 14])
                .style(surface_style)
                .into(),
                false,
            ),
            LoadView::Confirming { path, comparison } => (
                container(
                    column![
                        text("Start a new review?").size(16).color(FOREGROUND),
                        text("The current saved comments and viewed state will be cleared.")
                            .size(12)
                            .color(WARNING),
                        text(comparison.to_string())
                            .font(CODE_FONT)
                            .size(12)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .color(FOREGROUND),
                        repository_path(path, 68.0),
                        row![
                            button("Cancel")
                                .padding([7, 11])
                                .style(subtle_button)
                                .on_press(Message::CancelRepositoryLoad),
                            button("Start new review")
                                .padding([7, 11])
                                .style(accent_button)
                                .on_press(Message::ConfirmRepositoryLoad),
                        ]
                        .spacing(8),
                    ]
                    .spacing(12),
                )
                .max_width(560)
                .padding(16)
                .style(warning_style)
                .into(),
                true,
            ),
            LoadView::Failed { path, message } => (
                container(
                    column![
                        text("Could not load repository").size(16).color(DANGER),
                        repository_error(message),
                        repository_path(path, 68.0),
                        row![
                            button("Dismiss")
                                .padding([7, 11])
                                .style(subtle_button)
                                .on_press(Message::CancelRepositoryLoad),
                            button("Retry")
                                .padding([7, 11])
                                .style(accent_button)
                                .on_press(Message::RetryRepositoryLoad),
                        ]
                        .spacing(8),
                    ]
                    .spacing(10),
                )
                .max_width(620)
                .padding(16)
                .style(warning_style)
                .into(),
                true,
            ),
        };

        let layer = container(notice)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(if centered { 24 } else { 10 })
            .align_x(iced::alignment::Horizontal::Center);
        if centered {
            layer.align_y(iced::alignment::Vertical::Center).into()
        } else {
            layer.align_y(iced::alignment::Vertical::Top).into()
        }
    }

    #[cfg(test)]
    pub(super) fn current_generation(&self) -> Option<LoadGeneration> {
        match self.state {
            LoadState::Picking { generation }
            | LoadState::Confirming { generation, .. }
            | LoadState::Loading { generation, .. } => Some(generation),
            LoadState::Idle | LoadState::Failed { .. } => None,
        }
    }

    fn prepare(
        &mut self,
        generation: LoadGeneration,
        request: RepositoryRequest,
        needs_confirmation: bool,
    ) -> FolderSelection {
        if needs_confirmation {
            self.state = LoadState::Confirming {
                generation,
                request,
            };
            FolderSelection::Confirm
        } else {
            self.state = LoadState::Loading {
                generation,
                request: request.clone(),
                replacement_confirmed: false,
            };
            FolderSelection::Load {
                generation,
                request,
            }
        }
    }

    fn allocate_generation(&mut self) -> LoadGeneration {
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        LoadGeneration(self.next_generation)
    }
}

fn repository_path(path: &Path, height: f32) -> Element<'static, Message> {
    scrollable(
        text(path.to_string_lossy().into_owned())
            .font(CODE_FONT)
            .size(10)
            .wrapping(text::Wrapping::WordOrGlyph)
            .color(MUTED),
    )
    .height(Length::Fixed(height))
    .into()
}

fn repository_error(message: &str) -> Element<'static, Message> {
    scrollable(
        text(message.to_owned())
            .size(12)
            .wrapping(text::Wrapping::WordOrGlyph)
            .color(FOREGROUND),
    )
    .height(Length::Fixed(180.0))
    .into()
}

#[cfg(test)]
mod tests;
