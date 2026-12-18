//! Identity: a login becomes a stable user id.

use std::fmt;

use crate::UserId;

/// What a user shows to prove who they are.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Login {
    /// Whoever is at this machine, with nothing to prove.
    Local,
}

/// Who a login turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserRecord {
    pub user: UserId,
    /// `Player.Name`.
    pub name: String,
    /// `Player.DisplayName`.
    pub display_name: String,
}

/// A login was not accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoginError {
    /// This provider does not take this kind of login.
    Unsupported,
    /// The provider could not answer.
    Failed(String),
}

impl fmt::Display for LoginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoginError::Unsupported => f.write_str("this kind of login is not accepted here"),
            LoginError::Failed(why) => write!(f, "the login failed: {why}"),
        }
    }
}

impl std::error::Error for LoginError {}

/// Turns a login into a user. The same login always gives the same user id.
pub trait Identity {
    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError>;
}

/// One fixed user, for a game played alone: every local login is that user.
#[derive(Clone, Debug)]
pub struct LocalIdentity {
    user: UserRecord,
}

impl LocalIdentity {
    pub fn new(user: UserRecord) -> Self {
        LocalIdentity { user }
    }
}

impl Default for LocalIdentity {
    /// The user named `Player`, with the id 1.
    fn default() -> Self {
        LocalIdentity::new(UserRecord {
            user: UserId(1),
            name: "Player".to_owned(),
            display_name: "Player".to_owned(),
        })
    }
}

impl Identity for LocalIdentity {
    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError> {
        match login {
            Login::Local => Ok(self.user.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_login_is_always_the_same_user() {
        let mut identity = LocalIdentity::default();
        let first = identity.login(&Login::Local).unwrap();
        let second = identity.login(&Login::Local).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.user, UserId(1));
        assert_eq!(first.name, "Player");
    }
}
