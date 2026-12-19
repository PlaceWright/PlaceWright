//! Cross-origin access to the API: which pages served from another site may use it,
//! and the headers that tell a browser so.
//!
//! Only origins named by the coordinator's operator are allowed; none by default, and
//! never `*`. No credentials are involved: a guest's proof is in the join's body.

/// The methods the API takes: `POST` for the join, `GET` for health.
pub const ALLOW_METHODS: &str = "GET, POST";

/// The one header a page sends that a browser asks about first: a join's
/// `content-type` is `application/octet-stream`, which is not one it sends unasked.
pub const ALLOW_HEADERS: &str = "content-type";

/// How long, in seconds, a browser may keep a preflight's answer: ten minutes.
pub const MAX_AGE: &str = "600";

/// An origin as a browser sends it, `<scheme>://<host>[:<port>]`, checked and in lower
/// case, so it compares as a browser's `Origin` header does. `*`, `null`, a path and
/// any scheme but `http` and `https` are refused.
pub fn origin(text: &str) -> Result<String, String> {
    let wrong = |why: &str| format!("`{text}` is not an origin: {why}");
    let lower = text.trim().to_ascii_lowercase();
    let (scheme, rest) = lower
        .split_once("://")
        .ok_or_else(|| wrong("it needs `https://` or `http://` and a host"))?;
    if scheme != "https" && scheme != "http" {
        return Err(wrong("its scheme must be `https` or `http`"));
    }
    let host = rest.strip_suffix('/').unwrap_or(rest);
    if host.is_empty() {
        return Err(wrong("it has no host"));
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':' | '[' | ']');
    if !host.chars().all(plain) {
        return Err(wrong(
            "it is only a scheme, a host and a port, with no path",
        ));
    }
    Ok(format!("{scheme}://{host}"))
}

/// The origins allowed to use the API.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origins(Vec<String>);

impl Origins {
    /// Allows each of `origins`, each as [`origin`] gives it.
    pub fn new(origins: Vec<String>) -> Origins {
        Origins(origins)
    }

    /// Whether a page whose `Origin` header is `origin` may use the API.
    pub fn allows(&self, origin: &str) -> bool {
        self.0.iter().any(|allowed| allowed == origin)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_origin_is_a_scheme_and_a_host() {
        assert_eq!(
            origin("https://Games.Example.com/").as_deref(),
            Ok("https://games.example.com")
        );
        assert_eq!(
            origin("http://127.0.0.1:8080").as_deref(),
            Ok("http://127.0.0.1:8080")
        );
        for wrong in [
            "*",
            "null",
            "games.example.com",
            "ftp://x",
            "https://",
            "https://x/page",
            "https://x?a",
        ] {
            assert!(origin(wrong).is_err(), "{wrong}");
        }
        let origins = Origins::new(vec![origin("https://a.example").unwrap()]);
        assert!(origins.allows("https://a.example"));
        assert!(!origins.allows("https://b.example"));
        assert!(!origins.allows("http://a.example"));
    }
}
