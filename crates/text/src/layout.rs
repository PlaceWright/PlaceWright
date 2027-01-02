//! Laying out text: runs of one font and direction, lines, and where each glyph goes.

use std::ops::Range;
use std::rc::Rc;

use unicode_bidi::{BidiInfo, Level};
use unicode_segmentation::UnicodeSegmentation;

use crate::caret::Stop;
use crate::emoji;
use crate::face::Face;
use crate::families::{self, Choice, FontRef};
use crate::fonts::Fonts;
use crate::raster::{GlyphKey, StrokeJoin, STEPS};
use crate::rich::{self, Caps, Rich, Style};
use crate::shape::{self, Measures, Shaped, ShapedGlyph};
use crate::system::{self, StandIn, Tongue};
use crate::words;
use crate::Colour;

/// How much smaller than a capital a small capital is.
const SMALL_CAPITAL: f32 = 0.8;

/// A tab's width, in spaces.
const TAB: f32 = 4.0;

/// How far past an edge still counts as within it, in pixels: sums of widths are not
/// exact.
const SLACK: f32 = 0.01;

/// How much larger than its text size the oldest font is drawn, as Roblox draws it.
const LEGACY: f32 = 1.5;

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
    /// How many of the window's pixels one of these is. Letters are drawn at a whole size
    /// of the window's, and widths are counted in its pixels.
    pub pixels: f32,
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
            pixels: 1.0,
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
    /// The width and height the text takes, in whole pixels: `TextBounds`.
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
    /// How much of its cluster is before the end of each character of it, for the stops
    /// that know it.
    pub(crate) shares: Vec<f32>,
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
    /// Without the spaces at its end if it was broken there to fit.
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
    /// Whether it was broken to fit, and not by a newline or the text's end.
    pub wrapped: bool,
    pub(crate) stops: Range<usize>,
}

/// A stretch of text of one style, font and direction.
#[derive(Clone)]
struct Run {
    style: usize,
    choice: Choice,
    cut: Option<usize>,
    /// Those of the words' own font: one that stands in for it moves no line.
    measures: Measures,
    /// How high a line of the letters' own font is, in ems: how large they are.
    line: f32,
    /// Its own size in pixels, or its share of the text's.
    size: Size,
    pixels: f32,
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

    /// The em its letters are drawn at. They are a pixel of the window larger than the
    /// whole pixels of the text size, as Roblox was seen to draw them.
    fn em(&self, base: f32) -> f32 {
        self.em_of(self.line, base)
    }

    /// The em of the words' own font.
    fn own_em(&self, base: f32) -> f32 {
        self.em_of(self.measures.ascent + self.measures.descent, base)
    }

    fn em_of(&self, line: f32, base: f32) -> f32 {
        let size = self.size(base);
        if size <= 0.0 {
            return 0.0;
        }
        let drawn = ((size * self.pixels + 0.001).floor() + 1.0) / self.pixels;
        drawn / line
    }

    /// How far below a line's top its baseline is.
    fn ascent(&self, base: f32) -> f32 {
        let Measures {
            ascent, descent, ..
        } = self.measures;
        self.size(base) * ascent / (ascent + descent)
    }
}

struct Cluster {
    start: usize,
    end: usize,
    run: usize,
    /// In ems.
    advance: f32,
    glyphs: Range<usize>,
    /// Where the characters in it end, among [`Prepared::shares`]; none for as wide as each
    /// other.
    shares: Range<usize>,
    kind: Kind,
    /// Whether a line may start with it.
    breaks: bool,
    /// Whether it is part of the letter before it, from which no line parts it.
    clings: bool,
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
    shares: Vec<f32>,
    /// Each span's run in its own font, with no text.
    plain: Vec<Run>,
    bidi: Option<BidiInfo<'a>>,
    pending: bool,
    pixels: f32,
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
        let pixels = if request.pixels.is_finite() && request.pixels > 0.0 {
            request.pixels
        } else {
            1.0
        };
        let prepared = self.prepare(&content, spans, request.direction, pixels);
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
            _ if families::is_legacy(&request.face.family) => request.size * LEGACY,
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
                line.dots |= prepared.whole(line.width) > bounds[0] + SLACK;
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
            shares: prepared.shares.clone(),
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
        layout.fits &=
            prepared.whole(layout.size[0]) <= bounds[0] + SLACK && height <= bounds[1] + SLACK;

        let room = |axis: usize| match request.bounds {
            Some(bounds) if bounds[axis].is_finite() => bounds[axis],
            _ => [layout.size[0], height][axis],
        };
        let (across, down) = (room(0), room(1));
        layout.size = [prepared.whole(layout.size[0]), height].map(|n| (n - SLACK).ceil());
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
        pixels: f32,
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
            shares: Vec::new(),
            plain: Vec::with_capacity(spans.len()),
            bidi: mixed.then(|| BidiInfo::new(content, level)),
            pending: false,
            pixels,
        };
        let mut start = 0;
        let mut tongue = Tongue::new(content, &self.system.language);
        for (index, (end, style)) in spans.iter().enumerate() {
            self.prepare_span(&mut prepared, &mut tongue, start..*end, index, style);
            start = *end;
        }
        let starts = match !content.is_ascii() && content.chars().any(words::is_unspaced) {
            true => self.words.starts(content, &mut self.system),
            false => Vec::new(),
        };
        // Clusters are cut where a line may break by the characters on either side.
        let mut before: Option<char> = None;
        for cluster in &mut prepared.clusters {
            let text = &content[cluster.start..cluster.end];
            let first = text.chars().next();
            if let (Some(before), Some(first)) = (before, first) {
                cluster.clings = system::clings(first)
                    || (system::is_virama(before) && !is_space(first) && !first.is_ascii());
                let starts = || starts.binary_search(&cluster.start).is_ok();
                cluster.breaks = !cluster.clings && (may_break(before, first) || starts());
            }
            before = text.chars().next_back();
        }
        prepared.spans = spans;
        prepared
    }

    fn prepare_span(
        &mut self,
        prepared: &mut Prepared,
        tongue: &mut Tongue,
        range: Range<usize>,
        index: usize,
        style: &Style,
    ) {
        let content = tongue.text;
        let face = &style.face;
        let (choice, cut) = self.primary(&face.family, face.weight, face.italic);
        prepared.pending |= cut.is_none();
        let pixels = prepared.pixels;
        let level_at = |prepared: &Prepared, at: usize| {
            prepared
                .bidi
                .as_ref()
                .is_some_and(|bidi| bidi.levels.get(at).is_some_and(Level::is_rtl))
        };
        let mut measures = cut.map_or(Measures::ESTIMATE, |cut| self.at(cut).measures);
        if let Some((ascent, descent)) = choice.line {
            measures.ascent = ascent;
            measures.descent = descent;
        }
        let run = |piece: Gathered| {
            let share = if piece.small { SMALL_CAPITAL } else { 1.0 };
            Run {
                style: index,
                choice: piece.choice,
                cut: piece.cut,
                measures,
                line: piece.line,
                size: match style.size {
                    Some(size) => Size::Own(size * share),
                    None => Size::Share(share),
                },
                pixels,
                right_to_left: piece.right_to_left,
            }
        };
        let own = Gathered {
            choice,
            cut,
            line: measures.ascent + measures.descent,
            small: false,
            right_to_left: false,
        };
        // A run in the words' own font.
        let plain = |right_to_left| {
            run(Gathered {
                right_to_left,
                ..own
            })
        };
        prepared.plain.push(plain(false));
        if range.is_empty() {
            // No text at all: its one line is still as tall as its font.
            let level = level_at(prepared, 0);
            prepared.runs.push(plain(level));
            return;
        }

        // The run being gathered: where it starts, and what sets it apart.
        let mut from = range.start;
        let mut current: Option<Gathered> = None;
        let mut script = None;
        let mut characters = content[range.clone()].char_indices().peekable();
        while let Some((at, character)) = characters.next() {
            let at = range.start + at;
            if matches!(character, '\n' | '\r' | '\t') {
                if let Some(piece) = current.take() {
                    let run = run(piece);
                    self.shape_run(prepared, run, content, from..at, style.caps);
                }
                let mut end = at + 1;
                if character == '\r' && characters.next_if(|next| next.1 == '\n').is_some() {
                    end += 1;
                }
                let run = plain(level_at(prepared, at));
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
                    shares: 0..0,
                    kind: if character == '\t' {
                        Kind::Space
                    } else {
                        Kind::Newline
                    },
                    breaks: false,
                    clings: false,
                });
                prepared.runs.push(run);
                from = end;
                script = None;
                continue;
            }
            if let Some((glyph, length)) = self.emoji.at(&content[at..range.end]) {
                if let Some(piece) = current.take() {
                    let run = run(piece);
                    self.shape_run(prepared, run, content, from..at, style.caps);
                }
                let end = at + length;
                while characters
                    .next_if(|(next, _)| range.start + next < end)
                    .is_some()
                {}
                // It is as high and as wide as the line of the words' own font.
                let run = plain(level_at(prepared, at));
                let advance = run.measures.ascent + run.measures.descent;
                let first = prepared.glyphs.len();
                prepared.glyphs.push(ShapedGlyph {
                    id: glyph,
                    x: 0.0,
                    y: 0.0,
                    emoji: true,
                });
                prepared.clusters.push(Cluster {
                    start: at,
                    end,
                    run: prepared.runs.len(),
                    advance,
                    glyphs: first..first + 1,
                    shares: 0..0,
                    kind: Kind::Text,
                    breaks: false,
                    clings: false,
                });
                prepared.runs.push(run);
                from = end;
                script = None;
                continue;
            }
            // What is written on a letter is drawn with the letter's font.
            let length = cluster_at(&content[at..range.end]);
            let cluster = &content[at..at + length];
            while characters
                .next_if(|(next, _)| range.start + next < at + length)
                .is_some()
            {}
            let small = style.caps == Caps::Small
                && !character.to_uppercase().eq(std::iter::once(character));
            let right_to_left = level_at(prepared, at);
            let mut next = Gathered {
                small,
                right_to_left,
                ..own
            };
            let lacks = |fonts: &mut Fonts, cut: usize| !fonts.at_mut(cut).draws(cluster);
            let own_script = cluster.chars().find_map(shape::script_of);
            let shows = !character.is_whitespace()
                && !character.is_control()
                && !cluster.chars().all(shape::is_ignored);
            if !shows {
                // A mark that says how those about it are drawn stays with them.
                if let Some(current) = current.filter(|_| !character.is_whitespace()) {
                    next = Gathered { small, ..current };
                }
            } else if cut.is_some_and(|cut| lacks(self, cut)) {
                // A stop or a mark of no script of its own goes with the letters before it.
                let beside = current
                    .filter(|current| own_script.is_none() && current.choice != choice)
                    .and_then(|current| Some((current, current.cut?)))
                    .filter(|(_, cut)| !lacks(self, *cut));
                let language = tongue.at(at);
                let looks = (face.weight, face.italic);
                let found = match beside {
                    Some((current, cut)) => {
                        next.line = current.line;
                        StandIn::Font(current.choice, cut)
                    }
                    None => self.stand_in(cluster, &choice, looks, &language),
                };
                match found {
                    StandIn::Font(other, cut) => {
                        if beside.is_none() {
                            next.line = match other.file {
                                FontRef::System(_) => system::line_of(cluster),
                                _ => {
                                    let own = self.at(cut).measures;
                                    own.ascent + own.descent
                                }
                            };
                        }
                        next.choice = other;
                        next.cut = Some(cut);
                    }
                    StandIn::Coming => {
                        prepared.pending = true;
                        next.cut = None;
                        next.line = system::line_of(cluster);
                    }
                    StandIn::Drawn => {
                        if let Some(piece) = current.take() {
                            let run = run(piece);
                            self.shape_run(prepared, run, content, from..at, style.caps);
                        }
                        let end = at + system::piece_of(&content[at..range.end]).max(length);
                        while characters
                            .next_if(|(next, _)| range.start + next < end)
                            .is_some()
                        {}
                        next.line = system::line_of(cluster);
                        next.choice = Choice {
                            file: FontRef::Drawn,
                            weight: face.weight,
                            width: 100,
                            slant: face.italic,
                            bold: false,
                            line: None,
                        };
                        next.cut = None;
                        self.draw_piece(prepared, run(next), content, at..end, &language);
                        from = end;
                        script = None;
                        continue;
                    }
                    StandIn::None => {}
                }
            }
            let own = own_script;
            let other_script = own.is_some() && script.is_some() && own != script;
            if other_script || current.is_some_and(|current| current != next) {
                if let Some(piece) = current.take() {
                    let run = run(piece);
                    self.shape_run(prepared, run, content, from..at, style.caps);
                }
                from = at;
                script = None;
            }
            script = script.or(own);
            current = Some(next);
        }
        if let Some(piece) = current {
            let run = run(piece);
            self.shape_run(prepared, run, content, from..range.end, style.caps);
        }
    }

    /// Puts in a stretch of text that the system draws as one.
    fn draw_piece(
        &mut self,
        prepared: &mut Prepared,
        run: Run,
        content: &str,
        range: Range<usize>,
        language: &Rc<str>,
    ) {
        let text = &content[range.clone()];
        let looks = (run.choice.weight, run.choice.slant);
        let first = prepared.glyphs.len();
        let shares = prepared.shares.len();
        let mut advance = 0.0;
        if let Some((glyph, ends)) = self.piece(text, language, looks, run.right_to_left) {
            advance = ends.last().copied().unwrap_or(0.0);
            prepared.glyphs.push(ShapedGlyph {
                id: glyph,
                x: 0.0,
                y: 0.0,
                emoji: false,
            });
            if ends.len() > 1 && advance > 0.0 {
                prepared.shares.extend(ends.iter().map(|end| end / advance));
            }
        }
        prepared.clusters.push(Cluster {
            start: range.start,
            end: range.end,
            run: prepared.runs.len(),
            advance,
            glyphs: first..prepared.glyphs.len(),
            shares: shares..prepared.shares.len(),
            kind: Kind::Text,
            breaks: false,
            clings: false,
        });
        prepared.runs.push(run);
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
                    shares: 0..0,
                    kind,
                    breaks: false,
                    clings: false,
                }
            }));
    }
}

/// What sets a run that is being gathered apart from the next.
#[derive(Clone, Copy, PartialEq)]
struct Gathered {
    choice: Choice,
    cut: Option<usize>,
    /// As [`Run::line`].
    line: f32,
    small: bool,
    right_to_left: bool,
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
    /// How far a cluster moves the pen: whole 64ths of a pixel of the window, as font
    /// software counts.
    fn advance(&self, cluster: &Cluster, size: f32) -> f32 {
        let steps = 64.0 * self.pixels;
        (cluster.advance * self.runs[cluster.run].em(size) * steps + 0.001).floor() / steps
    }

    /// A width in whole pixels of the window, the nearest.
    fn whole(&self, width: f32) -> f32 {
        (width * self.pixels).round() / self.pixels
    }

    /// The lines at a size, broken to a width, and whether a word had to be split.
    fn lines(&self, size: f32, limit: f32) -> (Vec<Broken>, bool) {
        let mut lines = Vec::new();
        let mut split = false;
        // The spaces at the end of a line that was not broken there count, as far as
        // there is room.
        let ended = |line: Broken, at: usize, taken: f32| Broken {
            to: at,
            seen: at,
            width: line.width.max(taken.min(limit)),
            ..line
        };
        let mut line = Broken::from(0);
        // The room taken so far, spaces and all, and the last place to break.
        let mut taken = 0.0;
        let mut place: Option<Broken> = None;
        // The last place where a word that is too long may be split.
        let mut within: Option<Broken> = None;
        let mut at = 0;
        while at < self.clusters.len() {
            let cluster = &self.clusters[at];
            if cluster.kind == Kind::Newline {
                lines.push(ended(line, at, taken));
                at += 1;
                line = Broken::from(at);
                taken = 0.0;
                place = None;
                within = None;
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
                if !cluster.clings {
                    within = Some(here);
                }
                if self.whole(taken + self.advance(cluster, size)) > limit + SLACK {
                    let broken = place.take().unwrap_or_else(|| {
                        split = true;
                        within.unwrap_or(here)
                    });
                    within = None;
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
        lines.push(ended(line, at, taken));
        (lines, split)
    }

    /// A line's height, and how far its baseline is below its top.
    fn height(&self, line: &Broken, size: f32) -> (f32, f32) {
        let measure = |run: &Run| (run.size(size), run.ascent(size));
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
                && lines
                    .iter()
                    .all(|line| self.whole(line.width) <= bounds[0] + SLACK)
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

    /// The run dots at a line's end are drawn in: as the last cluster shown, in the words'
    /// own font.
    fn dots_run(&self, line: &Broken) -> Option<Run> {
        let last = line.seen.saturating_sub(1).max(line.from);
        let last = self.clusters.get(last).map(|cluster| cluster.run);
        let run = last.map(|run| &self.runs[run]).or(self.runs.first())?;
        Some(Run {
            size: run.size,
            right_to_left: run.right_to_left,
            ..self.plain[run.style].clone()
        })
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
        let dots = fonts.shape_text(&run, ELLIPSIS, false);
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
            shares: (cluster.shares.start as u32, cluster.shares.end as u32),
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
            let (file, em) = match glyph.emoji {
                true => {
                    let line = run.measures.ascent + run.measures.descent;
                    (FontRef::Emoji, em * line / emoji::SIDE)
                }
                false => (run.choice.file, em),
            };
            layout.glyphs.push(PlacedGlyph {
                key: GlyphKey {
                    file,
                    glyph: glyph.id,
                    weight: run.choice.weight,
                    width: run.choice.width,
                    slant: run.choice.slant,
                    bold: run.choice.bold,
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
        let dots = fonts.shape_text(&run, ELLIPSIS, false);
        let shown = end < pen.place.hidden_from;
        for dot in &dots.clusters {
            if shown {
                self.place_glyphs(&run, &dots.glyphs[dot.first..dot.last], pen, layout);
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
        let em = run.own_em(pen.place.size);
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

/// How long the character a text starts with is, with the marks on it.
fn cluster_at(text: &str) -> usize {
    let mut each = text.chars();
    match (each.next(), each.next()) {
        // Nothing is written on a letter that another plain one follows.
        (Some(first), None | Some('\0'..='\u{2ff}')) => first.len_utf8(),
        _ => text.graphemes(true).next().map_or(0, str::len),
    }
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
    // Tibetan puts a mark after each syllable, and Ethiopic may put one after each word.
    if matches!(before, '\u{f0b}' | '\u{1361}') {
        return !is_space(after)
            && !matches!(after, '\u{f0b}'..='\u{f14}' | '\u{1361}'..='\u{1368}');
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
