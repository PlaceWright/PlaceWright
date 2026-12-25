//! The file of the secrets a game's scripts may send.

use placewright_roles::WebSecret;
use toml_edit::{Document, Item};

/// The most secrets a game has.
pub const MOST_SECRETS: usize = 500;

/// The most characters a secret has.
pub const LONGEST_SECRET: usize = 1024;

/// Reads the secrets of a file's text: a table for each, named as the secret is, with its
/// `value` and the `domain` it may be sent to.
///
/// ```toml
/// [weather-key]
/// value = "..."
/// domain = "api.example.com"
/// ```
///
/// What is wrong is said without any value.
pub fn read_secrets(text: &str) -> Result<Vec<WebSecret>, String> {
    // The reader's own words quote the line, which may hold a secret.
    let file = Document::parse(text).map_err(|error| {
        let at = error.span().map_or(0, |span| span.start);
        let line = text.get(..at).unwrap_or(text).matches('\n').count() + 1;
        format!("line {line} is not TOML")
    })?;
    let mut secrets = Vec::new();
    for (name, item) in file.iter() {
        let table = item
            .as_table_like()
            .ok_or_else(|| format!("`{name}` is not a table with a `value` and a `domain`"))?;
        if let Some((other, _)) = table
            .iter()
            .find(|(key, _)| !matches!(*key, "value" | "domain"))
        {
            return Err(format!(
                "`{name}` has a field `{other}`, which no secret has"
            ));
        }
        let field = |key: &str| {
            let text = table.get(key).and_then(Item::as_str);
            text.filter(|text| !text.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("`{name}` needs a `{key}`, as text"))
        };
        let (value, domain) = (field("value")?, field("domain")?);
        if value.chars().count() > LONGEST_SECRET {
            return Err(format!(
                "`{name}` is longer than {LONGEST_SECRET} characters"
            ));
        }
        if value.chars().any(char::is_control) {
            return Err(format!("the value of `{name}` is more than one line"));
        }
        let host = domain.strip_prefix("*.").unwrap_or(&domain);
        if domain != "*" && (host.is_empty() || host.contains(['*', '/', ':', '@', ' '])) {
            return Err(format!(
                "the domain of `{name}` is not a host, `*.` and a domain, or `*`"
            ));
        }
        secrets.push(WebSecret {
            name: name.to_owned(),
            value,
            domain,
        });
    }
    if secrets.len() > MOST_SECRETS {
        return Err(format!("there are more than {MOST_SECRETS} secrets"));
    }
    Ok(secrets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_secrets_is_read() {
        let text = "[weather]\nvalue = \"abc\"\ndomain = \"api.example.com\"\n\
                    [\"two words\"]\nvalue = \"d e\"\ndomain = \"*.example.com\"\n";
        let secrets = read_secrets(text).unwrap();
        let read: Vec<_> = secrets
            .iter()
            .map(|s| (s.name.as_str(), s.value.as_str(), s.domain.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                ("weather", "abc", "api.example.com"),
                ("two words", "d e", "*.example.com")
            ]
        );
        assert_eq!(read_secrets("").unwrap(), []);
    }

    #[test]
    fn what_is_wrong_is_said_without_the_value() {
        for (text, why) in [
            ("[a]\nvalue = \"hidden\n", "line 2 is not TOML"),
            ("a = \"hidden\"", "`a` is not a table"),
            ("[a]\nvalue = \"hidden\"", "`a` needs a `domain`"),
            ("[a]\nvalue = 5\ndomain = \"*\"", "`a` needs a `value`"),
            (
                "[a]\nvalue = \"hidden\"\ndomain = \"https://a.example\"",
                "the domain of `a` is not a host",
            ),
            (
                "[a]\nvalue = \"hidden\"\ndomain = \"*\"\nkey = 1",
                "a field `key`",
            ),
        ] {
            let error = read_secrets(text).unwrap_err();
            assert!(error.contains(why), "{error}");
            assert!(!error.contains("hidden"), "{error}");
        }
        let long = format!("[a]\nvalue = \"{}\"\ndomain = \"*\"", "x".repeat(1025));
        assert!(read_secrets(&long).unwrap_err().contains("longer than"));
    }
}
