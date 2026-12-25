//! Laying out text: runs of one font and direction, lines, and where each glyph goes.

use std::ops::Range;
use std::rc::Rc;

use unicode_bidi::{BidiInfo, Level};
use unicode_segmentation::UnicodeSegmentation;

use crate::caret::Stop;
use crate::face::Face;
use crate::families::Choice;
use crate::fonts::Fonts;
use crate::raster::{GlyphKey, StrokeJoin, STEPS};
use crate::rich::{self, Caps, Rich, Style};
use crate::shape::{self, Measures, Shaped, ShapedGlyph};
use crate::Colour;

/// How much smaller than a capital a small capital is.
const SMALL_CAPITAL: f32 = 0.8;

/// A tab's width, in spaces.
const TAB: f32 = 4.0;

/// How far past an edge still counts as within it, in pixels: sums of widths are not
/// exact.
const SLACK: f32 = 0.01;

const ELLIPSIS: &str = "...";

/// What to lay out.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub text: &'a str,
    /// Whether the text is rich text. Text whose markup is wrong is shown as it is.
    pub rich: bool,
    pub face: &'a Face,
    /// The height of a line, in pixels, as `TextSize` gives it.
    pub size: f32,
    /// How far apart lines are, as a multiple of their height.
    pub line_height: f32,
    /// The box the text is for, in pixels. Either side may be infinite. Without one the
    /// text is aligned in its own size.
    pub bounds: Option<[f32; 2]>,
    /// Whether lines are broken to the box's width, and those below it left out.
    pub wrapped: bool,
    /// `TextScaled`: the least and the greatest size. The text wraps, at the largest
    /// whole size at which it fits the box, and `size` is not used.
    pub scaled: Option<(f32, f32)>,
    pub truncate: Truncate,
    pub x_align: Align,
    pub y_align: Align,
    /// Shows only so many characters, laid out as though all were shown.
    pub max_graphemes: Option<usize>,
    pub direction: Direction,
    /// The OpenType features it is shaped with, with commas between. A list that is wrong
    /// asks for none: see [`features_error`](crate::features_error).
    pub features: &'a str,
}

impl<'a> Request<'a> {
    /// Plain text on lines of its own, with no box, from the top left.
    pub fn new(text: &'a str, face: &'a Face, size: f32) -> Request<'a> {
        Request {
            text,
            rich: false,
            face,
            size,
            line_height: 1.0,
            bounds: None,
            wrapped: false,
            scaled: None,
            truncate: Truncate::None,
            x_align: Align::Start,
            y_align: Align::Start,
            max_graphemes: None,
            direction: Direction::Auto,
            features: "",
        }
    }
}

/// What becomes of text too large for its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Truncate {
    #[default]
    None,
    /// Dots after the last whole word that fits.
    AtEnd,
    /// Dots after the last character that fits.
    SplitWord,
}

/// Where text stands along one side of its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// Left, or top.
    #[default]
    Start,
    Centre,
    /// Right, or bottom.
    End,
}

/// Which way a paragraph runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    /// As its first letter does.
    #[default]
    Auto,
    LeftToRight,
    RightToLeft,
}

/// Text laid out. Places are in pixels from the box's top left corner, y down.
#[derive(Clone, Debug)]
pub struct TextLayout {
    /// The width and height the text takes: `TextBounds`.
    pub size: [f32; 2],
    /// The size it is drawn at, which `scaled` chose if it was given.
    pub text_size: f32,
    /// Whether all of it is within the box, with nothing cut off.
    pub fits: bool,
    /// Whether a font it needs has not come: it is laid out by estimate, and text in that
    /// font has no glyphs yet.
    pub pending: bool,
    /// The text without its tags.
    pub content: Rc<str>,
    pub glyphs: Vec<PlacedGlyph>,
    pub rects: Vec<Rect>,
    /// At least one, even of no text.
    pub lines: Vec<Line>,
    pub(crate) stops: Vec<Stop>,
}

/// A glyph and where its pen stands: draw [`GlyphKey`]'s picture `left` and `top` from
/// there. Both are whole pixels, so the letters are sharp when the box is on one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    pub key: GlyphKey,
    pub x: f32,
    /// The baseline.
    pub y: f32,
    /// A colour of its own, from rich text.
    pub colour: Option<Colour>,
    pub transparency: Option<f32>,
    /// A stroke of its own, from rich text: draw [`GlyphKey::stroked`] beneath it.
    pub stroke: Option<Stroke>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub colour: Colour,
    /// In pixels, or, if it is `scaled`, a share of the box's shorter side.
    pub width: f32,
    pub scaled: bool,
    pub join: StrokeJoin,
    pub transparency: f32,
}

/// A filled rectangle of rich text, on whole pixels up and down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub kind: RectKind,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// None for the text's own colour.
    pub colour: Option<Colour>,
    pub transparency: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RectKind {
    /// Drawn beneath the glyphs.
    Mark,
    Underline,
    /// Drawn over the glyphs.
    Strikethrough,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The bytes of the content on it, without the newline that ends it.
    pub start: usize,
    pub end: usize,
    pub x: f32,
    pub y: f32,
    /// Without the spaces at its end.
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
    /// Whether it was broken to fit, and not by a newline or the text's end.
    pub wrapped: bool,
    pub(crate) stops: Range<usize>,
}

/// A stretch of text of one style, font and direction.
struct Run {
    style: usize,
    choice: Choice,
    cut: Option<usize>,
    measures: Measures,
    /// Its own size in pixels, or its share of the text's.
    size: Size,
    right_to_left: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Size {
    Own(f32),
    Share(f32),
}

impl Run {
    fn size(&self, base: f32) -> f32 {
        match self.size {
            Size::Own(size) => size,
            Size::Share(share) => base * share,
        }
    }

    /// The em, for which the ascent and descent together are the text size.
    fn em(&self, base: f32) -> f32 {
        self.size(base) / (self.measures.ascent + self.measures.descent)
    }
}

struct Cluster {
    start: usize,
    end: usize,
    run: usize,
    /// In ems.
    advance: f32,
    glyphs: Range<usize>,
    kind: Kind,
    /// Whether a line may start with it.
    breaks: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Space,
    Newline,
}

/// Text shaped and not yet broken into lines: the same at every size.
struct Prepared<'a> {
    spans: Vec<(usize, Style)>,
    runs: Vec<Run>,
    clusters: Vec<Cluster>,
    glyphs: Vec<ShapedGlyph>,
    bidi: Option<BidiInfo<'a>>,
    pending: bool,
}

/// A line as the clusters on it.
#[derive(Clone, Copy)]
struct Broken {
    from: usize,
    to: usize,
    /// The end of the clusters that show: the spaces after them take no room.
    seen: usize,
    width: f32,
    wrapped: bool,
    dots: bool,
}

impl Broken {
    fn from(cluster: usize) -> Broken {
        Broken {
            from: cluster,
            to: cluster,
            seen: cluster,
            width: 0.0,
            wrapped: false,
            dots: false,
        }
    }
}

impl Fonts {
    /// Lays out text in the fonts held. Fonts it needs and does not have are told by
    /// [`Fonts::take_wanted`].
    pub fn layout(&mut self, request: &Request) -> TextLayout {
        let marked = request.rich && request.text.contains(['<', '&']);
        let parsed = marked
            .then(|| rich::parse(request.text, request.face))
            .flatten();
        let Rich { content, spans } = parsed.unwrap_or_else(|| Rich {
            content: request.text.to_string(),
            spans: vec![(request.text.len(), Style::plain(request.face))],
        });
        self.feature(request.features);
        let prepared = self.prepare(&content, spans, request.direction);
        let bounds = request.bounds.unwrap_or([f32::INFINITY; 2]);
        let line_height = if request.line_height.is_finite() {
            request.line_height.max(0.0)
        } else {
            1.0
        };
        let wrapped = request.wrapped || request.scaled.is_some();
        let limit = if wrapped { bounds[0] } else { f32::INFINITY };
        let size = match request.scaled {
            Some(range) if request.bounds.is_some() => {
                prepared.largest(range, bounds, line_height, request.size)
            }
            _ => request.size,
        };
        let size = if size.is_finite() { size.max(0.0) } else { 0.0 };

        let (mut lines, _) = prepared.lines(size, limit);
        let mut fits = true;
        // Lines below the box are left out; the first always shows.
        if wrapped || request.truncate != Truncate::None {
            let mut bottom = 0.0;
            let mut kept = 0;
            for line in &lines {
                let height = prepared.height(line, size).0;
                bottom += if kept == 0 {
                    height
                } else {
                    height * line_height
                };
                if kept > 0 && bottom > bounds[1] + SLACK {
                    break;
                }
                kept += 1;
            }
            if kept < lines.len() {
                fits = false;
                lines.truncate(kept);
                if request.truncate != Truncate::None {
                    lines[kept - 1].dots = true;
                }
            }
        }
        if request.truncate != Truncate::None {
            for line in &mut lines {
                line.dots |= line.width > bounds[0] + SLACK;
                if line.dots {
                    fits = false;
                    prepared.shorten(self, line, size, bounds[0], request.truncate);
                }
            }
        }

        let hidden_from = request
            .max_graphemes
            .and_then(|count| content.grapheme_indices(true).nth(count))
            .map_or(usize::MAX, |(at, _)| at);
        let mut layout = TextLayout {
            size: [0.0; 2],
            text_size: size,
            fits,
            pending: prepared.pending,
            content: Rc::from(content.as_str()),
            glyphs: Vec::with_capacity(prepared.glyphs.len()),
            rects: Vec::new(),
            lines: Vec::with_capacity(lines.len()),
            stops: Vec::with_capacity(prepared.clusters.len()),
        };
        let mut height = 0.0;
        for (at, line) in lines.iter().enumerate() {
            let tall = prepared.height(line, size).0;
            height += if at == 0 { tall } else { tall * line_height };
            layout.size[0] = layout.size[0].max(line.width);
        }
        layout.size[1] = height;
        layout.fits &= layout.size[0] <= bounds[0] + SLACK && height <= bounds[1] + SLACK;

        let room = |axis: usize| match request.bounds {
            Some(bounds) if bounds[axis].is_finite() => bounds[axis],
            _ => layout.size[axis],
        };
        let (across, down) = (room(0), room(1));
        let mut top = offset(request.y_align, down - height);
        for (at, line) in lines.iter().enumerate() {
            let (tall, ascent) = prepared.height(line, size);
            if at > 0 {
                top += tall * (line_height - 1.0);
            }
            let baseline = (top + ascent).round();
            let x = offset(request.x_align, across - line.width);
            let place = Place {
                x,
                baseline,
                ascent,
                height: tall,
                size,
                hidden_from,
            };
            prepared.place(self, line, &content, &place, &mut layout);
            top += tall;
        }
        layout
    }

    /// Splits text into runs and shapes each.
    fn prepare<'a>(
        &mut self,
        content: &'a str,
        spans: Vec<(usize, Style)>,
        direction: Direction,
    ) -> Prepared<'a> {
        let level = match direction {
            Direction::Auto => None,
            Direction::LeftToRight => Some(Level::ltr()),
            Direction::RightToLeft => Some(Level::rtl()),
        };
        let mixed = direction == Direction::RightToLeft
            || (!content.is_ascii() && content.chars().any(is_right_to_left));
        let mut prepared = Prepared {
            spans: Vec::new(),
            runs: Vec::new(),
            clusters: Vec::with_capacity(content.len()),
            glyphs: Vec::with_capacity(content.len()),
            bidi: mixed.then(|| BidiInfo::new(content, level)),
            pending: false,
        };
        let mut start = 0;
        for (index, (end, style)) in spans.iter().enumerate() {
            self.prepare_span(&mut prepared, content, start..*end, index, style);
            start = *end;
        }
        // Clusters are cut where a line may break by the characters on either side.
        let mut before: Option<char> = None;
        for cluster in &mut prepared.clusters {
            let text = &content[cluster.start..cluster.end];
            let first = text.chars().next();
            if let (Some(before), Some(first)) = (before, first) {
                cluster.breaks = may_break(before, first);
            }
            before = text.chars().next_back();
        }
        prepared.spans = spans;
        prepared
    }

    fn prepare_span(
        &mut self,
        prepared: &mut Prepared,
        content: &str,
        range: Range<usize>,
        index: usize,
        style: &Style,
    ) {
        let face = &style.face;
        let (choice, cut) = self.primary(&face.family, face.weight, face.italic);
        prepared.pending |= cut.is_none();
        let level_at = |prepared: &Prepared, at: usize| {
            prepared
                .bidi
                .as_ref()
                .is_some_and(|bidi| bidi.levels.get(at).is_some_and(Level::is_rtl))
        };
        let run = |fonts: &Fonts, choice: Choice, cut: Option<usize>, small, right_to_left| {
            let mut measures = cut.map_or(Measures::ESTIMATE, |cut| fonts.at(cut).measures);
            if let Some((ascent, descent)) = choice.line {
                measures.ascent = ascent;
                measures.descent = descent;
            }
            let share = if small { SMALL_CAPITAL } else { 1.0 };
            Run {
                style: index,
                choice,
                cut,
                measures,
                size: match style.size {
                    Some(size) => Size::Own(size * share),
                    None => Size::Share(share),
                },
                right_to_left,
            }
        };
        if range.is_empty() {
            // No text at all: its one line is still as tall as its font.
            prepared
                .runs
                .push(run(self, choice, cut, false, level_at(prepared, 0)));
            return;
        }

        // The run being gathered: where it starts, and what sets it apart.
        let mut from = range.start;
        let mut current: Option<(Choice, Option<usize>, bool, bool)> = None;
        let mut script = None;
        let mut characters = content[range.clone()].char_indices().peekable();
        while let Some((at, character)) = characters.next() {
            let at = range.start + at;
            if matches!(character, '\n' | '\r' | '\t') {
                if let Some((choice, cut, small, rtl)) = current.take() {
                    let run = run(self, choice, cut, small, rtl);
                    self.shape_run(prepared, run, content, from..at, style.caps);
                }
                let mut end = at + 1;
                if character == '\r' && characters.next_if(|next| next.1 == '\n').is_some() {
                    end += 1;
                }
                let run = run(self, choice, cut, false, level_at(prepared, at));
                let advance = if character == '\t' {
                    TAB * self.space(&run)
                } else {
                    0.0
                };
                prepared.clusters.push(Cluster {
                    start: at,
                    end,
                    run: prepared.runs.len(),
                    advance,
                    glyphs: 0..0,
                    kind: if character == '\t' {
                        Kind::Space
                    } else {
                        Kind::Newline
                    },
                    breaks: false,
                });
                prepared.runs.push(run);
                from = end;
                script = None;
                continue;
            }
            let small = style.caps == Caps::Small
                && !character.to_uppercase().eq(std::iter::once(character));
            let mut found = (choice, cut);
            if let Some(cut) = cut.filter(|cut| !self.at(*cut).has(character)) {
                if joins(character) {
                    // A mark is drawn with the font of the letter it is on.
                    if let Some(current) = &current {
                        found = (current.0, current.1);
                    }
                } else if !character.is_whitespace() && !character.is_control() {
                    found = match self.stand_in(character, &choice) {
                        Some((other, cut)) => (other, Some(cut)),
                        None => (choice, Some(cut)),
                    };
                }
            }
            let next = (found.0, found.1, small, level_at(prepared, at));
            let own = shape::script_of(character);
            let other_script = own.is_some() && script.is_some() && own != script;
            if other_script || current.is_some_and(|current| current != next) {
                if let Some((choice, cut, small, rtl)) = current.take() {
                    let run = run(self, choice, cut, small, rtl);
                    self.shape_run(prepared, run, content, from..at, style.caps);
                }
                from = at;
                script = None;
            }
            script = script.or(own);
            current = Some(next);
        }
        if let Some((choice, cut, small, rtl)) = current {
            let run = run(self, choice, cut, small, rtl);
            self.shape_run(prepared, run, content, from..range.end, style.caps);
        }
    }

    fn shape_text(&mut self, run: &Run, text: &str, capitals: bool) -> Rc<Shaped> {
        match run.cut {
            Some(cut) => self.at_mut(cut).shape(text, run.right_to_left, capitals),
            None => Rc::new(shape::estimate(text)),
        }
    }

    fn space(&mut self, run: &Run) -> f32 {
        let shaped = self.shape_text(run, " ", false);
        shaped.clusters.first().map_or(0.25, |space| space.advance)
    }

    fn shape_run(
        &mut self,
        prepared: &mut Prepared,
        run: Run,
        content: &str,
        range: Range<usize>,
        caps: Caps,
    ) {
        let text = &content[range.clone()];
        let shaped = self.shape_text(&run, text, caps != Caps::None);
        let first = prepared.glyphs.len();
        prepared.glyphs.extend_from_slice(&shaped.glyphs);
        let index = prepared.runs.len();
        prepared.runs.push(run);
        prepared
            .clusters
            .extend(shaped.clusters.iter().map(|cluster| {
                let text = &text[cluster.start..cluster.end];
                let kind = if text.chars().all(is_space) {
                    Kind::Space
                } else {
                    Kind::Text
                };
                Cluster {
                    start: range.start + cluster.start,
                    end: range.start + cluster.end,
                    run: index,
                    advance: cluster.advance,
                    glyphs: first + cluster.first..first + cluster.last,
                    kind,
                    breaks: false,
                }
            }));
    }
}

/// Where a line goes.
struct Place {
    x: f32,
    baseline: f32,
    ascent: f32,
    height: f32,
    size: f32,
    /// Content from this byte on is laid out and not shown.
    hidden_from: usize,
}

impl Prepared<'_> {
    fn advance(&self, cluster: &Cluster, size: f32) -> f32 {
        cluster.advance * self.runs[cluster.run].em(size)
    }

    /// The lines at a size, broken to a width, and whether a word had to be split.
    fn lines(&self, size: f32, limit: f32) -> (Vec<Broken>, bool) {
        let mut lines = Vec::new();
        let mut split = false;
        let mut line = Broken::from(0);
        // The room taken so far, spaces and all, and the last place to break.
        let mut taken = 0.0;
        let mut place: Option<Broken> = None;
        let mut at = 0;
        while at < self.clusters.len() {
            let cluster = &self.clusters[at];
            if cluster.kind == Kind::Newline {
                lines.push(Broken { to: at, ..line });
                at += 1;
                line = Broken::from(at);
                taken = 0.0;
                place = None;
                continue;
            }
            let shown = line.seen > line.from;
            if cluster.kind == Kind::Text && shown {
                let here = Broken {
                    to: at,
                    wrapped: true,
                    ..line
                };
                if cluster.breaks {
                    place = Some(here);
                }
                if taken + self.advance(cluster, size) > limit + SLACK {
                    let broken = place.take().unwrap_or_else(|| {
                        split = true;
                        here
                    });
                    lines.push(broken);
                    at = broken.to;
                    line = Broken::from(at);
                    taken = 0.0;
                    continue;
                }
            }
            taken += self.advance(cluster, size);
            at += 1;
            if cluster.kind == Kind::Text {
                line.seen = at;
                line.width = taken;
            }
        }
        lines.push(Broken { to: at, ..line });
        (lines, split)
    }

    /// A line's height, and how far its baseline is below its top.
    fn height(&self, line: &Broken, size: f32) -> (f32, f32) {
        let measure = |run: &Run| (run.size(size), run.measures.ascent * run.em(size));
        let clusters = &self.clusters[line.from..line.to];
        // A line with nothing on it is as tall as what is next to it.
        let Some(first) = clusters
            .first()
            .or_else(|| self.clusters.get(line.from))
            .or_else(|| self.clusters.last())
        else {
            return self.runs.first().map_or((0.0, 0.0), measure);
        };
        let mut run = first.run;
        let mut tallest = measure(&self.runs[run]);
        for cluster in clusters {
            if cluster.run != run {
                run = cluster.run;
                let other = measure(&self.runs[run]);
                // Another font beside the text's own does not move its line, unless it
                // is of another size.
                if other.0 > tallest.0 {
                    tallest = other;
                }
            }
        }
        tallest
    }

    /// The largest whole size from the least to the greatest at which the text fits the
    /// box with no word split, or the least.
    fn largest(&self, range: (f32, f32), bounds: [f32; 2], line_height: f32, usual: f32) -> f32 {
        let least = range.0.max(1.0).min(range.1.max(1.0));
        let greatest = range.1.max(least).min(bounds[1].max(least));
        if !greatest.is_finite() {
            return usual;
        }
        let fits = |size: f32| {
            let (lines, split) = self.lines(size, bounds[0]);
            let mut height = 0.0;
            for (at, line) in lines.iter().enumerate() {
                let tall = self.height(line, size).0;
                height += if at == 0 { tall } else { tall * line_height };
            }
            !split
                && height <= bounds[1] + SLACK
                && lines.iter().all(|line| line.width <= bounds[0] + SLACK)
        };
        let (mut low, mut high) = (least.ceil() as u32, greatest.floor() as u32);
        if low > high || !fits(low as f32) {
            return least;
        }
        while low < high {
            let middle = (low + high).div_ceil(2);
            if fits(middle as f32) {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        low as f32
    }

    /// The run dots at a line's end are drawn in: that of the last cluster shown.
    fn dots_run(&self, line: &Broken) -> Option<&Run> {
        let last = line.seen.saturating_sub(1).max(line.from);
        self.clusters
            .get(last)
            .map(|cluster| &self.runs[cluster.run])
            .or(self.runs.first())
    }

    /// Cuts a line short so that it and its dots are within a width.
    fn shorten(
        &self,
        fonts: &mut Fonts,
        line: &mut Broken,
        size: f32,
        limit: f32,
        truncate: Truncate,
    ) {
        let Some(run) = self.dots_run(line) else {
            return;
        };
        let dots = fonts.shape_text(run, ELLIPSIS, false);
        let dots = dots.clusters.iter().map(|dot| dot.advance).sum::<f32>() * run.em(size);
        // The last place the text may end, at any character and at the end of a word.
        let mut any = (line.from, 0.0);
        let mut word = None;
        let (mut taken, mut shown) = (0.0, (line.from, 0.0));
        for at in line.from..=line.seen {
            let cluster = self.clusters.get(at).filter(|_| at < line.seen);
            let ends_word =
                cluster.is_none_or(|cluster| cluster.kind == Kind::Space || cluster.breaks);
            if shown.1 + dots <= limit + SLACK {
                any = shown;
                if ends_word && shown.0 > line.from {
                    word = Some(shown);
                }
            }
            if let Some(cluster) = cluster {
                taken += self.advance(cluster, size);
                if cluster.kind == Kind::Text {
                    shown = (at + 1, taken);
                }
            }
        }
        let (seen, width) = match truncate {
            Truncate::AtEnd => word.unwrap_or(any),
            _ => any,
        };
        line.to = seen;
        line.seen = seen;
        line.width = width + dots;
    }

    /// Puts a line's glyphs, rectangles and caret stops into the layout.
    fn place(
        &self,
        fonts: &mut Fonts,
        line: &Broken,
        content: &str,
        place: &Place,
        layout: &mut TextLayout,
    ) {
        let clusters = &self.clusters[line.from..line.to];
        let start = clusters
            .first()
            .or_else(|| self.clusters.get(line.from))
            .map_or(content.len(), |cluster| cluster.start);
        let end = clusters.last().map_or(start, |cluster| cluster.end);
        let first_stop = layout.stops.len();
        layout.stops.extend(clusters.iter().map(|cluster| Stop {
            start: cluster.start,
            end: cluster.end,
            x: place.x,
            width: self.advance(cluster, place.size),
            right_to_left: self.runs[cluster.run].right_to_left,
        }));

        let paragraph = self.bidi.as_ref().and_then(|bidi| {
            let paragraph = bidi
                .paragraphs
                .iter()
                .find(|paragraph| paragraph.range.contains(&start))?;
            Some((bidi, paragraph))
        });
        let right_to_left = paragraph.is_some_and(|(_, paragraph)| paragraph.level.is_rtl());
        let mut pen = Pen {
            x: place.x,
            place,
            bar: None,
        };
        if right_to_left {
            // The line's end is on the left: its dots, and its spaces beyond the edge.
            if line.dots {
                self.place_dots(fonts, line, &mut pen, end, layout);
            }
            pen.x -= clusters[line.seen - line.from..]
                .iter()
                .map(|cluster| self.advance(cluster, place.size))
                .sum::<f32>();
        }
        match paragraph.filter(|_| start < end) {
            None => {
                for at in line.from..line.to {
                    self.place_cluster(line, at, first_stop, &mut pen, layout);
                }
            }
            Some((bidi, paragraph)) => {
                let (levels, runs) = bidi.visual_runs(paragraph, start..end);
                for run in runs {
                    let from = clusters.partition_point(|cluster| cluster.start < run.start);
                    let to = clusters.partition_point(|cluster| cluster.start < run.end);
                    let mut each = |at| {
                        self.place_cluster(line, line.from + at, first_stop, &mut pen, layout);
                    };
                    if levels[run.start].is_rtl() {
                        (from..to).rev().for_each(&mut each);
                    } else {
                        (from..to).for_each(&mut each);
                    }
                }
            }
        }
        self.end_bar(&mut pen, layout);
        if line.dots && !right_to_left {
            self.place_dots(fonts, line, &mut pen, end, layout);
        }
        layout.lines.push(Line {
            start,
            end,
            x: place.x,
            y: place.baseline - place.ascent,
            width: line.width,
            height: place.height,
            baseline: place.baseline,
            wrapped: line.wrapped,
            stops: first_stop..layout.stops.len(),
        });
    }

    fn place_cluster(
        &self,
        line: &Broken,
        at: usize,
        first_stop: usize,
        pen: &mut Pen,
        layout: &mut TextLayout,
    ) {
        let cluster = &self.clusters[at];
        let run = &self.runs[cluster.run];
        let advance = self.advance(cluster, pen.place.size);
        layout.stops[first_stop + at - line.from].x = pen.x;
        let shows = at < line.seen && cluster.start < pen.place.hidden_from;
        if shows {
            self.place_glyphs(run, &self.glyphs[cluster.glyphs.clone()], pen, layout);
            let style = &self.spans[run.style].1;
            let barred = style.underline || style.strikethrough || style.mark.is_some();
            match &mut pen.bar {
                Some(bar) if self.runs[bar.run].style == run.style => bar.to = pen.x + advance,
                _ => {
                    self.end_bar(pen, layout);
                    if barred {
                        pen.bar = Some(Bar {
                            run: cluster.run,
                            from: pen.x,
                            to: pen.x + advance,
                        });
                    }
                }
            }
        }
        pen.x += advance;
    }

    fn place_glyphs(&self, run: &Run, glyphs: &[ShapedGlyph], pen: &Pen, layout: &mut TextLayout) {
        if glyphs.is_empty() {
            return;
        }
        let em = run.em(pen.place.size);
        let style = &self.spans[run.style].1;
        for glyph in glyphs {
            let quarters = ((pen.x + glyph.x * em) * STEPS).round();
            let whole = (quarters / STEPS).floor();
            layout.glyphs.push(PlacedGlyph {
                key: GlyphKey {
                    file: run.choice.file,
                    glyph: glyph.id,
                    weight: run.choice.weight,
                    width: run.choice.width,
                    slant: run.choice.slant,
                    em: GlyphKey::em_of(em),
                    step: (quarters - whole * STEPS) as u8,
                    stroke: 0,
                    join: StrokeJoin::Round,
                    blur: 0,
                },
                x: whole,
                y: (pen.place.baseline - glyph.y * em).round(),
                colour: style.colour,
                transparency: style.transparency,
                stroke: style.stroke,
            });
        }
    }

    fn place_dots(
        &self,
        fonts: &mut Fonts,
        line: &Broken,
        pen: &mut Pen,
        end: usize,
        layout: &mut TextLayout,
    ) {
        let Some(run) = self.dots_run(line) else {
            return;
        };
        let em = run.em(pen.place.size);
        let dots = fonts.shape_text(run, ELLIPSIS, false);
        let shown = end < pen.place.hidden_from;
        for dot in &dots.clusters {
            if shown {
                self.place_glyphs(run, &dots.glyphs[dot.first..dot.last], pen, layout);
            }
            pen.x += dot.advance * em;
        }
    }

    /// Draws the rectangles of the stretch the pen has just left.
    fn end_bar(&self, pen: &mut Pen, layout: &mut TextLayout) {
        let Some(bar) = pen.bar.take() else {
            return;
        };
        let run = &self.runs[bar.run];
        let em = run.em(pen.place.size);
        let style = &self.spans[run.style].1;
        let mut add = |kind, y: f32, height: f32, colour, transparency| {
            layout.rects.push(Rect {
                kind,
                x: bar.from,
                y,
                width: bar.to - bar.from,
                height,
                colour,
                transparency,
            });
        };
        if let Some(mark) = style.mark {
            let top = (pen.place.baseline - pen.place.ascent).round();
            add(
                RectKind::Mark,
                top,
                pen.place.height.round().max(1.0),
                Some(mark.colour),
                Some(mark.transparency),
            );
        }
        for (wanted, kind, (above, thick)) in [
            (style.underline, RectKind::Underline, run.measures.underline),
            (
                style.strikethrough,
                RectKind::Strikethrough,
                run.measures.strikethrough,
            ),
        ] {
            if wanted {
                add(
                    kind,
                    (pen.place.baseline - above * em).round(),
                    (thick * em).round().max(1.0),
                    style.colour,
                    style.transparency,
                );
            }
        }
    }
}

/// Where the next cluster of a line goes.
struct Pen<'a> {
    x: f32,
    place: &'a Place,
    bar: Option<Bar>,
}

/// A stretch of one style being underlined, struck through or marked.
struct Bar {
    run: usize,
    from: f32,
    to: f32,
}

fn offset(align: Align, room: f32) -> f32 {
    match align {
        Align::Start => 0.0,
        Align::Centre => room / 2.0,
        Align::End => room,
    }
}

/// Whether a character may hang past a line's end and a line may break after it.
fn is_space(character: char) -> bool {
    character == '\u{200b}'
        || (character.is_whitespace() && !matches!(character, '\u{a0}' | '\u{202f}' | '\u{2007}'))
}

/// Whether a character is drawn on or joined to the one before it.
fn joins(character: char) -> bool {
    matches!(character, '\u{300}'..='\u{36f}' | '\u{200d}' | '\u{20d0}'..='\u{20ff}' | '\u{fe00}'..='\u{fe0f}')
}

fn is_right_to_left(character: char) -> bool {
    matches!(character, '\u{590}'..='\u{8ff}' | '\u{200f}' | '\u{202b}' | '\u{202e}' | '\u{2067}'
        | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

/// Whether a line may break between two characters: after a space, and on either side of
/// a character of Chinese, Japanese or Korean but for the marks that stay with it.
fn may_break(before: char, after: char) -> bool {
    if is_space(before) {
        return !is_space(after);
    }
    if !is_ideographic(before) && !is_ideographic(after) {
        return false;
    }
    const OPENING: &str = "([{（［｛「『【〈《〔";
    const CLOSING: &str =
        ")]}!?,.:;%…、。，．：；！？）］｝」』】〉》〕ーぁぃぅぇぉっゃゅょァィゥェォッャュョ";
    !is_space(after)
        && !matches!(before, '\u{a0}' | '\u{202f}' | '\u{2060}')
        && !matches!(after, '\u{a0}' | '\u{202f}' | '\u{2060}')
        && !OPENING.contains(before)
        && !CLOSING.contains(after)
}

fn is_ideographic(character: char) -> bool {
    matches!(character, '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}'
        | '\u{ff00}'..='\u{ffef}' | '\u{1f300}'..='\u{1faff}' | '\u{20000}'..='\u{3ffff}')
}
