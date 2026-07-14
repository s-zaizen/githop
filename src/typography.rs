use iced::Font;

pub(crate) const MICRO_SIZE: f32 = 10.0;
pub(crate) const CAPTION_SIZE: f32 = 11.0;
pub(crate) const BODY_SIZE: f32 = 12.0;
pub(crate) const PRIMARY_SIZE: f32 = 13.0;
pub(crate) const SECTION_SIZE: f32 = 14.0;
pub(crate) const PANEL_TITLE_SIZE: f32 = 15.0;
pub(crate) const DIALOG_TITLE_SIZE: f32 = 16.0;
pub(crate) const BRAND_SIZE: f32 = 17.0;

pub(crate) const CODE_FONT: Font = Font::with_name("JetBrains Mono NL");
pub(crate) const CODE_FONT_BYTES: &[u8] =
    include_bytes!("../assets/fonts/jetbrains-mono/JetBrainsMonoNL-Regular.ttf");

#[cfg(test)]
mod tests;
