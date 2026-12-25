//! What the developer allows a game server's scripts outside the game, as flags of the
//! program that runs it and as environment variables a launcher hands to its servers.

use std::fmt;

use placewright_roles::{TextFilter, Web, WebSecret};

use crate::{read_secrets, text_filter, Reach, WebClient};

/// The flags, each also a variable.
const SECRETS: (&str, &str) = ("--secrets", "PLACEWRIGHT_SECRETS");
const FILTER: (&str, &str) = ("--text-filter", "PLACEWRIGHT_TEXT_FILTER");
const PRIVATE: (&str, &str) = ("--http-allow-private", "PLACEWRIGHT_HTTP_ALLOW_PRIVATE");

/// The settings.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// The file of the secrets scripts may send.
    pub secrets: Option<String>,
    /// The text filter: a service's address, which may hold a key, or a file of words.
    pub filter: Option<String>,
    /// Whether requests may reach the server's own machine and network.
    pub private: bool,
}

impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings")
            .field("secrets", &self.secrets)
            .field("filter", &self.filter.is_some())
            .field("private", &self.private)
            .finish()
    }
}

/// What the settings give a game server.
pub struct Opened {
    pub web: Box<dyn Web>,
    pub secrets: Vec<WebSecret>,
    pub filter: Option<Box<dyn TextFilter>>,
}

impl Settings {
    /// Whether a flag is one of these.
    pub fn is_flag(flag: &str) -> bool {
        [SECRETS.0, FILTER.0, PRIVATE.0].contains(&flag)
    }

    /// Takes a flag if it is one of these. `value` reads the word after it, told what it
    /// is.
    pub fn take(
        &mut self,
        flag: &str,
        value: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            _ if flag == SECRETS.0 => self.secrets = Some(value("a file")?),
            _ if flag == FILTER.0 => self.filter = Some(value("a URL or a file")?),
            _ if flag == PRIVATE.0 => self.private = true,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Fills in what no flag gave from the environment, which `variable` reads.
    pub fn or_from(mut self, variable: impl Fn(&str) -> Option<String>) -> Settings {
        self.secrets = self.secrets.or_else(|| variable(SECRETS.1));
        self.filter = self.filter.or_else(|| variable(FILTER.1));
        self.private |= variable(PRIVATE.1).is_some_and(|text| text == "1");
        self
    }

    /// The variables that give another process the same settings, which keeps them out of
    /// the list of processes.
    pub fn variables(&self) -> Vec<(&'static str, String)> {
        let secrets = self.secrets.clone().map(|file| (SECRETS.1, file));
        let filter = self.filter.clone().map(|filter| (FILTER.1, filter));
        let private = self.private.then(|| (PRIVATE.1, "1".to_owned()));
        secrets.into_iter().chain(filter).chain(private).collect()
    }

    /// Makes what the settings say. `read` reads a file's text.
    pub fn open(&self, read: impl Fn(&str) -> Result<String, String>) -> Result<Opened, String> {
        let secrets = match &self.secrets {
            Some(file) => read_secrets(&read(file)?).map_err(|why| format!("`{file}`: {why}"))?,
            None => Vec::new(),
        };
        let filter = match &self.filter {
            Some(setting) => Some(text_filter(setting, &read)?),
            None => None,
        };
        let reach = if self.private {
            Reach::Everywhere
        } else {
            Reach::Public
        };
        Ok(Opened {
            web: Box::new(WebClient::new(reach)),
            secrets,
            filter,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launcher_hands_its_servers_the_flags_it_was_given() {
        let mut given = Settings::default();
        let words = ["secrets.toml", "https://a.example/?key=hidden"];
        for (flag, word) in [SECRETS.0, FILTER.0].into_iter().zip(words) {
            assert!(Settings::is_flag(flag));
            assert_eq!(given.take(flag, |_| Ok(word.to_owned())), Ok(true));
        }
        assert_eq!(given.take(PRIVATE.0, |_| Err(String::new())), Ok(true));
        assert_eq!(given.take("--other", |_| Err(String::new())), Ok(false));
        let variables = given.variables();
        let read = |name: &str| {
            let found = variables.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| value.clone())
        };
        assert_eq!(Settings::default().or_from(read), given);
        assert!(!format!("{given:?}").contains("hidden"));
        assert_eq!(Settings::default().or_from(|_| None), Settings::default());
    }

    #[test]
    fn files_are_read_as_a_server_starts() {
        let settings = Settings {
            secrets: Some("s".to_owned()),
            filter: Some("w".to_owned()),
            private: false,
        };
        let opened = settings.open(|file| {
            Ok(match file {
                "s" => "[a]\nvalue = \"b\"\ndomain = \"*\"".to_owned(),
                _ => "bad".to_owned(),
            })
        });
        let opened = opened.unwrap_or_else(|why| panic!("{why}"));
        assert_eq!((opened.secrets.len(), opened.filter.is_some()), (1, true));
        let wrong = settings.open(|_| Ok("nonsense".to_owned()));
        assert!(wrong.is_err_and(|why| why == "`s`: line 1 is not TOML"));
    }
}
