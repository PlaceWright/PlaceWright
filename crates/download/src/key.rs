//! The developer's API keys, which no message, log or file of ours ever shows.

use std::fmt;

/// An API key. Its text is had only by [`ApiKey::expose`]; printing one shows nothing
/// of it.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    /// A key as pasted, the space round it dropped. Why not, if it cannot be one: a key
    /// is one run of plain characters, as it is sent in a request's header.
    pub fn new(text: &str) -> Result<ApiKey, &'static str> {
        let text = text.trim();
        if text.is_empty() {
            return Err("paste an API key first");
        }
        if !text.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("an API key has no spaces or line breaks in it. Copy it again");
        }
        Ok(ApiKey(text.to_owned()))
    }

    /// The key itself: for the request that carries it and the store that keeps it, and
    /// nothing else.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The key's last four characters, to tell one from another; none of a short one.
    pub fn hint(&self) -> String {
        match self.0.len() {
            32.. => format!("...{}", &self.0[self.0.len() - 4..]),
            _ => "...".to_owned(),
        }
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(hidden)")
    }
}

/// A key and the name the developer gave it, as `My account`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedKey {
    pub name: String,
    pub key: ApiKey,
}

impl NamedKey {
    /// A key under a name of one short line. Why not, if either cannot be one.
    pub fn new(name: &str, key: &str) -> Result<NamedKey, &'static str> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
            return Err("give the key a name of one short line, as My account");
        }
        Ok(NamedKey {
            name: name.to_owned(),
            key: ApiKey::new(key)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_one_run_of_characters_and_is_never_shown() {
        let key = ApiKey::new("  made-up/key+1== \n").unwrap();
        assert_eq!(key.expose(), "made-up/key+1==");
        assert_eq!(
            (format!("{key:?}"), key.hint()),
            ("ApiKey(hidden)".into(), "...".into())
        );
        let long = ApiKey::new(&format!("{}wxyz", "a".repeat(40))).unwrap();
        assert_eq!(long.hint(), "...wxyz");
        assert!(ApiKey::new(" ").is_err());
        assert!(ApiKey::new("two words").is_err());
        assert!(ApiKey::new("two\r\nlines").is_err());
        assert_eq!(NamedKey::new(" Mine ", "k").unwrap().name, "Mine");
        assert!(NamedKey::new("", "k").is_err() && NamedKey::new("a\nb", "k").is_err());
    }
}
