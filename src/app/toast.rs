use iced::{Subscription, time};

const DISPLAY_DURATION: time::Duration = time::Duration::from_millis(3_500);

#[derive(Default)]
pub(super) struct ToastState {
    notice: Option<Notice>,
}

struct Notice {
    message: String,
    expires_at: time::Instant,
}

impl ToastState {
    pub(super) fn show(&mut self, message: impl Into<String>, now: time::Instant) {
        self.notice = Some(Notice {
            message: message.into(),
            expires_at: now + DISPLAY_DURATION,
        });
    }

    pub(super) fn dismiss(&mut self) {
        self.notice = None;
    }

    pub(super) fn expire(&mut self, now: time::Instant) -> bool {
        if self
            .notice
            .as_ref()
            .is_some_and(|notice| now >= notice.expires_at)
        {
            self.notice = None;
            true
        } else {
            false
        }
    }

    pub(super) fn message(&self) -> Option<&str> {
        self.notice.as_ref().map(|notice| notice.message.as_str())
    }

    pub(super) fn subscription(&self) -> Subscription<time::Instant> {
        if self.notice.is_some() {
            time::every(time::milliseconds(250))
        } else {
            Subscription::none()
        }
    }
}

#[cfg(test)]
mod tests;
