use super::*;

#[test]
fn bundled_code_font_is_a_nonempty_truetype_font() {
    assert!(CODE_FONT_BYTES.len() > 100_000);
    assert_eq!(&CODE_FONT_BYTES[..4], &[0, 1, 0, 0]);
}
