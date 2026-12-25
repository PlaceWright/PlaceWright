//! A line that gives back what went into it a while ago.

pub(super) struct Delay {
    line: Vec<f32>,
    at: usize,
}

impl Delay {
    /// One that can go `longest` samples back.
    pub(super) fn new(longest: usize) -> Delay {
        Delay {
            line: vec![0.0; longest + 2],
            at: 0,
        }
    }

    pub(super) fn push(&mut self, x: f32) {
        self.at = if self.at + 1 >= self.line.len() {
            0
        } else {
            self.at + 1
        };
        self.line[self.at] = x;
    }

    /// What went in `back` samples before the last that did.
    pub(super) fn read(&self, back: usize) -> f32 {
        let back = back.min(self.line.len() - 1);
        let at = if back <= self.at {
            self.at - back
        } else {
            self.at + self.line.len() - back
        };
        self.line[at]
    }

    /// As [`read`](Self::read), between two samples.
    pub(super) fn between(&self, back: f32) -> f32 {
        let whole = back.max(0.0).floor();
        let (near, far) = (self.read(whole as usize), self.read(whole as usize + 1));
        near + (far - near) * (back.max(0.0) - whole)
    }

    pub(super) fn longest(&self) -> usize {
        self.line.len() - 2
    }
}
