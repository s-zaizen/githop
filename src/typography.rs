use iced::Font;

pub(crate) const CODE_FONT: Font = Font::with_name("JetBrains Mono NL");
pub(crate) const CODE_FONT_BYTES: &[u8] =
    include_bytes!("../assets/fonts/jetbrains-mono/JetBrainsMonoNL-Regular.ttf");

#[cfg(test)]
mod tests;
