//! The update's state as the title bar shows it (updates.ts's tracker): a found update
//! downloads by itself, so "available" goes straight to downloading, and a downloaded one
//! stays ready to install whatever a later check says.

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Downloading {
        version: String,
        percent: u8,
    },
    Ready {
        version: String,
    },
    /// A copy run from the build folder has no installer to update.
    Unsupported,
    Error(String),
}

const CHECK_FAILED: &str =
    "Não deu para procurar atualizações. Confira sua internet e tente de novo.";

#[derive(Debug, Default)]
pub struct Tracker {
    current: UpdateStatus,
}

impl Tracker {
    pub fn status(&self) -> &UpdateStatus {
        &self.current
    }

    fn is_ready(&self) -> bool {
        matches!(self.current, UpdateStatus::Ready { .. })
    }

    /// Checking or downloading: another check now would only start over.
    pub fn is_busy(&self) -> bool {
        matches!(
            self.current,
            UpdateStatus::Checking | UpdateStatus::Downloading { .. }
        )
    }

    pub fn checking(&mut self) {
        if !self.is_ready() && !matches!(self.current, UpdateStatus::Downloading { .. }) {
            self.current = UpdateStatus::Checking;
        }
    }

    pub fn available(&mut self, version: &str) {
        if !self.is_ready() {
            self.current = UpdateStatus::Downloading {
                version: version.to_owned(),
                percent: 0,
            };
        }
    }

    pub fn progress(&mut self, percent: f64) {
        if let UpdateStatus::Downloading { percent: shown, .. } = &mut self.current {
            *shown = percent.round().clamp(0.0, 100.0) as u8;
        }
    }

    pub fn downloaded(&mut self, version: &str) {
        self.current = UpdateStatus::Ready {
            version: version.to_owned(),
        };
    }

    pub fn not_available(&mut self) {
        if !self.is_ready() {
            self.current = UpdateStatus::UpToDate;
        }
    }

    pub fn failed(&mut self) {
        if !self.is_ready() {
            self.current = UpdateStatus::Error(CHECK_FAILED.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_from_checking_to_downloading_to_ready() {
        let mut tracker = Tracker::default();
        tracker.checking();
        assert_eq!(tracker.status(), &UpdateStatus::Checking);
        assert!(tracker.is_busy());
        tracker.available("1.2.0");
        tracker.progress(41.6);
        assert_eq!(
            tracker.status(),
            &UpdateStatus::Downloading {
                version: "1.2.0".into(),
                percent: 42
            }
        );
        tracker.progress(250.0);
        assert!(matches!(
            tracker.status(),
            UpdateStatus::Downloading { percent: 100, .. }
        ));
        tracker.downloaded("1.2.0");
        assert_eq!(
            tracker.status(),
            &UpdateStatus::Ready {
                version: "1.2.0".into()
            }
        );
        assert!(!tracker.is_busy());
    }

    #[test]
    fn a_ready_update_survives_later_checks() {
        let mut tracker = Tracker::default();
        tracker.downloaded("1.2.0");
        tracker.checking();
        tracker.not_available();
        tracker.failed();
        tracker.available("1.3.0");
        assert_eq!(
            tracker.status(),
            &UpdateStatus::Ready {
                version: "1.2.0".into()
            }
        );
    }

    #[test]
    fn says_up_to_date_or_why_it_failed() {
        let mut tracker = Tracker::default();
        tracker.checking();
        tracker.not_available();
        assert_eq!(tracker.status(), &UpdateStatus::UpToDate);
        tracker.failed();
        assert_eq!(tracker.status(), &UpdateStatus::Error(CHECK_FAILED.into()));
        tracker.progress(50.0);
        assert_eq!(tracker.status(), &UpdateStatus::Error(CHECK_FAILED.into()));
    }

    #[test]
    fn a_check_during_a_download_keeps_the_download() {
        let mut tracker = Tracker::default();
        tracker.available("1.2.0");
        tracker.checking();
        assert!(matches!(tracker.status(), UpdateStatus::Downloading { .. }));
    }
}
