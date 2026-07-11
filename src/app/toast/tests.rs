use super::*;

#[test]
fn a_new_notice_replaces_the_previous_one_and_expires() {
    let now = time::Instant::now();
    let mut toast = ToastState::default();
    toast.show("first", now);
    toast.show("second", now);
    assert_eq!(toast.message(), Some("second"));
    assert!(!toast.expire(now + DISPLAY_DURATION - time::milliseconds(1)));
    assert!(toast.expire(now + DISPLAY_DURATION));
    assert_eq!(toast.message(), None);
}
