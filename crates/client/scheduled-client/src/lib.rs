//! Shared client values used before establishing a session.

use scheduled_types::Authority;

#[derive(Clone, Copy, Debug, Default)]
pub enum Session {
    #[default]
    Disconnected,
    Connected(Authority),
}

impl Session {
    pub fn authority(&self) -> Option<&Authority> {
        match self {
            Self::Disconnected => None,
            Self::Connected(authority) => Some(authority),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_client_has_no_authority() {
        assert!(Session::default().authority().is_none());
    }
}
