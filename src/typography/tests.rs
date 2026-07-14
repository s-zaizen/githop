use super::*;

#[test]
fn bundled_code_font_is_a_nonempty_truetype_font() {
    assert!(CODE_FONT_BYTES.len() > 100_000);
    assert_eq!(&CODE_FONT_BYTES[..4], &[0, 1, 0, 0]);
}

#[test]
fn ui_type_scale_is_readable_and_strictly_increasing() {
    let scale = [
        MICRO_SIZE,
        CAPTION_SIZE,
        BODY_SIZE,
        PRIMARY_SIZE,
        SECTION_SIZE,
        PANEL_TITLE_SIZE,
        DIALOG_TITLE_SIZE,
        BRAND_SIZE,
    ];

    assert_eq!(scale[0], 10.0);
    assert!(scale.windows(2).all(|sizes| sizes[0] < sizes[1]));
}
