//! The moderation hook: what says how a text a player wrote may be shown to others.

use crate::{RequestId, UserId};

/// Where a text is to be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextContext {
    /// To everyone, such as on a sign.
    Public,
    /// To the few who are part of a conversation.
    Private,
}

impl TextContext {
    pub fn name(self) -> &'static str {
        match self {
            TextContext::Public => "public",
            TextContext::Private => "private",
        }
    }
}

/// A text to be filtered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterRequest {
    pub text: String,
    /// Who wrote it.
    pub from: UserId,
    /// Who will read it, or `None` for everyone.
    pub to: Option<UserId>,
    pub context: TextContext,
}

/// Filters texts for one game server. Asked, then polled, as the stores are: neither
/// call waits.
pub trait TextFilter {
    /// Begins a request. Every one is answered once, in any order.
    fn request(&mut self, request: FilterRequest) -> RequestId;

    /// The texts as they may be shown, or why one could not be filtered, in which case it
    /// must not be shown.
    fn poll(&mut self) -> Vec<(RequestId, Result<String, String>)>;
}

/// The filter of a list of words: each is shown as as many `#` as it has characters,
/// wherever it stands as a word, in capitals or not.
#[derive(Clone, Debug, Default)]
pub struct WordFilter {
    /// In lower case, each with no space around it.
    words: Vec<Vec<char>>,
    last: u64,
    answers: Vec<(RequestId, Result<String, String>)>,
}

impl WordFilter {
    /// A filter of the words of a text, one a line. An empty line, and one that starts
    /// with `//`, is skipped. A line may be several words.
    pub fn new(list: &str) -> WordFilter {
        let lines = list.lines().map(str::trim);
        let words = lines.filter(|line| !line.is_empty() && !line.starts_with("//"));
        WordFilter {
            words: words
                .map(|word| word.chars().map(plain).collect())
                .collect(),
            ..WordFilter::default()
        }
    }

    /// The text as it may be shown.
    pub fn filter(&self, text: &str) -> String {
        let mut shown: Vec<char> = text.chars().collect();
        let read: Vec<char> = shown.iter().copied().map(plain).collect();
        let in_word = |at: Option<&char>| at.is_some_and(|c| c.is_alphanumeric());
        for word in &self.words {
            for start in 0..read.len() {
                let end = start + word.len();
                if read.get(start..end) != Some(word)
                    || start > 0 && in_word(read.get(start - 1))
                    || in_word(read.get(end))
                {
                    continue;
                }
                for c in &mut shown[start..end] {
                    if !c.is_whitespace() {
                        *c = '#';
                    }
                }
            }
        }
        shown.into_iter().collect()
    }
}

/// A character as it is compared: in lower case, if that is one character.
fn plain(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => c,
    }
}

impl TextFilter for WordFilter {
    fn request(&mut self, request: FilterRequest) -> RequestId {
        self.last += 1;
        let id = RequestId(self.last);
        self.answers.push((id, Ok(self.filter(&request.text))));
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, Result<String, String>)> {
        std::mem::take(&mut self.answers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listed_word_is_hidden_where_it_stands_alone() {
        let filter = WordFilter::new("// not for children\ndarn\n\n  Two Words \nÉté\n");
        for (text, shown) in [
            ("oh darn it", "oh #### it"),
            ("DARN, Darn!", "####, ####!"),
            ("darning and undarn", "darning and undarn"),
            ("my two words here", "my ### ##### here"),
            ("l'été", "l'###"),
            ("", ""),
            ("not for children", "not for children"),
        ] {
            assert_eq!(filter.filter(text), shown);
        }
    }

    #[test]
    fn each_request_is_answered_once() {
        let mut filter = WordFilter::new("bad");
        let request = FilterRequest {
            text: "bad day".to_owned(),
            from: UserId(1),
            to: None,
            context: TextContext::Public,
        };
        let id = filter.request(request);
        assert_eq!(filter.poll(), [(id, Ok("### day".to_owned()))]);
        assert_eq!(filter.poll(), []);
    }
}
