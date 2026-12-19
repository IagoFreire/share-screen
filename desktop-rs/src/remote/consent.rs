//! The presenter's own record of who they handed control to, checked apart from the relay:
//! control starts only for the person this presenter clicked "Dar controle" for, in this live.

#[derive(Default)]
pub struct Consent {
    allowed: Option<String>,
}

impl Consent {
    /// This presenter clicked "Dar controle" for `user_id`.
    pub fn allowed(&mut self, user_id: &str) {
        self.allowed = Some(user_id.to_owned());
    }

    pub fn permits(&self, user_id: &str) -> bool {
        self.allowed.as_deref() == Some(user_id)
    }

    pub fn clear(&mut self) {
        self.allowed = None;
    }

    /// Control ended for `user_id`: forget them, but not someone handed control since.
    pub fn ended_for(&mut self, user_id: &str) {
        if self.permits(user_id) {
            self.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_control_only_for_who_was_allowed_here() {
        let mut consent = Consent::default();
        assert!(!consent.permits("7"));
        consent.allowed("7");
        assert!(!consent.permits("8"));
        assert!(consent.permits("7"));
        consent.clear();
        assert!(!consent.permits("7"));
    }

    #[test]
    fn an_ending_for_someone_else_keeps_the_new_grant() {
        let mut consent = Consent::default();
        consent.allowed("8");
        consent.ended_for("7");
        assert!(consent.permits("8"));
        consent.ended_for("8");
        assert!(!consent.permits("8"));
    }
}
