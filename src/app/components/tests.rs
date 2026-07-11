use super::*;

#[test]
fn middle_elision_bounds_long_unicode_paths() {
    let path = "src/非常に長いディレクトリ名/review/important_component.rs";
    let elided = middle_elide(path, 24);

    assert!(UnicodeWidthStr::width(elided.as_str()) <= 24);
    assert!(elided.starts_with("src/"));
    assert!(elided.ends_with("component.rs"));
    assert!(elided.contains('…'));
    assert_eq!(middle_elide("src/lib.rs", 24), "src/lib.rs");
    assert_eq!(middle_elide(path, 1), "…");
    assert_eq!(middle_elide(path, 0), "");
}
