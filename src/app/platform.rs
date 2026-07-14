use std::path::PathBuf;

#[cfg(target_os = "macos")]
const COMMAND_PREFIX: &str = "⌘";
#[cfg(not(target_os = "macos"))]
const COMMAND_PREFIX: &str = "Ctrl+";

pub(super) fn command_shortcut(key: &str) -> String {
    format!("{COMMAND_PREFIX}{key}")
}

pub(super) fn load_cjk_font() -> Option<Vec<u8>> {
    [
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "C:\\Windows\\Fonts\\YuGothR.ttc",
        "C:\\Windows\\Fonts\\meiryo.ttc",
    ]
    .iter()
    .find_map(|path| std::fs::read(path).ok())
}

pub(super) async fn pick_repository(initial_directory: Option<PathBuf>) -> Option<PathBuf> {
    let mut dialog = rfd::AsyncFileDialog::new().set_title("Open Git repository");
    if let Some(directory) = initial_directory {
        dialog = dialog.set_directory(directory);
    }
    dialog
        .pick_folder()
        .await
        .map(|handle| handle.path().to_owned())
}
