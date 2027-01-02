//! Where a caret stands in laid-out text, and which place in the text a point is at.

use unicode_segmentation::UnicodeSegmentation;

use crate::layout::TextLayout;

/// A caret: a line up and down at `x`, from `y` for `height` pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    pub x: f32,
    pub y: f32,
    pub height: f32,
}

/// Where a cluster of a line stands: what a caret is placed by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stop {
    pub start: usize,
    pub end: usize,
    pub x: f32,
    pub width: f32,
    pub right_to_left: bool,
    /// Where the characters in it end, from the first to the last not included, among
    /// [`TextLayout::shares`]. None where each is as wide as another.
    pub shares: (u32, u32),
}

impl Stop {
    /// Where a caret stands before a share of the cluster, 0 for all of it.
    fn at(&self, share: f32) -> f32 {
        let share = if self.right_to_left {
            1.0 - share
        } else {
            share
        };
        self.x + self.width * share
    }

    /// Each place a caret can stand in the cluster but its end, with its share.
    fn places<'a>(&'a self, layout: &'a TextLayout) -> impl Iterator<Item = (usize, f32)> + 'a {
        let shares = &layout.shares[self.shares.0 as usize..self.shares.1 as usize];
        let graphemes = layout.content[self.start..self.end].graphemes(true);
        let count = graphemes.clone().count().max(1) as f32;
        let mut at = self.start;
        graphemes.enumerate().map(move |(index, grapheme)| {
            let place = at;
            at += grapheme.len();
            let even = index as f32 / count;
            let before = index.checked_sub(1).and_then(|before| shares.get(before));
            (place, before.copied().unwrap_or(even))
        })
    }
}

impl TextLayout {
    /// The caret before byte `offset` of [`TextLayout::content`]. An offset inside a
    /// character stands before the character, and one past the end at the end. Where a
    /// line was wrapped the caret is at the start of the next one.
    pub fn caret(&self, offset: usize) -> Caret {
        let offset = offset.min(self.content.len());
        let at = self.lines.partition_point(|line| line.start <= offset);
        let line = &self.lines[at.saturating_sub(1)];
        let stops = &self.stops[line.stops.clone()];
        let found = stops.partition_point(|stop| stop.start <= offset);
        let x = match found.checked_sub(1).map(|at| &stops[at]) {
            None => stops.first().map_or(line.x, |stop| stop.at(0.0)),
            Some(stop) if offset >= stop.end => stop.at(1.0),
            Some(stop) => stop
                .places(self)
                .take_while(|(place, _)| *place <= offset)
                .last()
                .map_or(stop.x, |(_, share)| stop.at(share)),
        };
        Caret {
            x,
            y: line.y,
            height: line.height,
        }
    }

    /// The byte offset of the content whose caret is nearest to a point, on the line the
    /// point is level with. It is always between two characters.
    pub fn offset_at(&self, x: f32, y: f32) -> usize {
        let at = self
            .lines
            .iter()
            .position(|line| y < line.y + line.height)
            .unwrap_or(self.lines.len() - 1);
        let line = &self.lines[at];
        let stops = &self.stops[line.stops.clone()];
        let mut best = (f32::INFINITY, line.start);
        let mut offer = |offset: usize, place: f32| {
            let away = (place - x).abs();
            if away < best.0 {
                best = (away, offset);
            }
        };
        for stop in stops {
            for (offset, share) in stop.places(self) {
                offer(offset, stop.at(share));
            }
        }
        // The end of a wrapped line is the start of the next, where its caret is.
        if let Some(last) = stops.last().filter(|_| !line.wrapped) {
            offer(last.end, last.at(1.0));
        }
        best.1
    }
}
