//! What the editor has to say: how opening went, what is wrong with a person's own files,
//! and what the engine could not show.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Plain,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub level: Level,
    pub words: String,
    /// How many times it was said in a row.
    pub times: usize,
}

/// How many lines are kept.
const MOST: usize = 2000;

#[derive(Debug, Default)]
pub struct Output {
    lines: Vec<Line>,
    said: u64,
}

impl Output {
    pub fn say(&mut self, level: Level, words: impl Into<String>) {
        let words = words.into();
        self.said += 1;
        if let Some(last) = self.lines.last_mut() {
            if (last.level, &last.words) == (level, &words) {
                last.times += 1;
                return;
            }
        }
        if self.lines.len() == MOST {
            self.lines.remove(0);
        }
        self.lines.push(Line {
            level,
            words,
            times: 1,
        });
    }

    /// How many lines were said in all.
    pub fn said(&self) -> u64 {
        self.said
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }
}
