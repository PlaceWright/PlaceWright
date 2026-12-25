//! Rich text: the markup Roblox's public guide describes, read into plain text and the
//! style of each stretch of it.

use crate::face::Face;
use crate::layout::Stroke;
use crate::raster::StrokeJoin;
use crate::Colour;

/// How a stretch of text differs from the rest.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Style {
    pub face: Face,
    /// A size of its own, in pixels.
    pub size: Option<f32>,
    pub caps: Caps,
    pub underline: bool,
    pub strikethrough: bool,
    pub colour: Option<Colour>,
    pub transparency: Option<f32>,
    pub stroke: Option<Stroke>,
    pub mark: Option<Mark>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Caps {
    None,
    Upper,
    /// Small letters as capitals of a smaller size.
    Small,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mark {
    pub colour: Colour,
    pub transparency: f32,
}

impl Style {
    pub fn plain(face: &Face) -> Style {
        Style {
            face: face.clone(),
            size: None,
            caps: Caps::None,
            underline: false,
            strikethrough: false,
            colour: None,
            transparency: None,
            stroke: None,
            mark: None,
        }
    }
}

/// Text without its tags, and each stretch's end and style, in order.
#[derive(Debug, PartialEq)]
pub(crate) struct Rich {
    pub content: String,
    pub spans: Vec<(usize, Style)>,
}

/// Reads marked-up text. None when the markup is wrong: an unknown tag or attribute, a
/// value that cannot be read, a tag left open or closed out of order.
pub(crate) fn parse(text: &str, face: &Face) -> Option<Rich> {
    let mut content = String::with_capacity(text.len());
    let mut spans: Vec<(usize, Style)> = Vec::new();
    let mut open: Vec<(String, Style)> = Vec::new();
    let mut style = Style::plain(face);
    let mut rest = text;
    while let Some(at) = rest.find(['<', '&']) {
        content.push_str(&rest[..at]);
        rest = &rest[at..];
        if rest.starts_with('&') {
            let (character, length) = escape(rest).unwrap_or(('&', 1));
            content.push(character);
            rest = &rest[length..];
            continue;
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = &comment[comment.find("-->")? + 3..];
            continue;
        }
        let (tag, after) = Tag::read(&rest[1..])?;
        rest = after;
        if tag.name == "br" {
            if !tag.attributes.is_empty() || tag.closing {
                return None;
            }
            content.push('\n');
            continue;
        }
        end_span(&mut spans, content.len(), &style);
        if tag.closing {
            let (name, before) = open.pop()?;
            if name != tag.name || !tag.attributes.is_empty() {
                return None;
            }
            style = before;
        } else {
            let changed = tag.apply(&style)?;
            if !tag.empty {
                open.push((tag.name, std::mem::replace(&mut style, changed)));
            }
        }
    }
    if !open.is_empty() {
        return None;
    }
    content.push_str(rest);
    end_span(&mut spans, content.len(), &style);
    if spans.is_empty() {
        spans.push((0, style));
    }
    Some(Rich { content, spans })
}

/// Ends the stretch of `style` at `end`, joining it to the one before if they are alike.
fn end_span(spans: &mut Vec<(usize, Style)>, end: usize, style: &Style) {
    if spans.last().map_or(0, |span| span.0) == end {
        return;
    }
    match spans.last_mut() {
        Some(last) if last.1 == *style => last.0 = end,
        _ => spans.push((end, style.clone())),
    }
}

fn escape(text: &str) -> Option<(char, usize)> {
    [
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&quot;", '"'),
        ("&apos;", '\''),
        ("&amp;", '&'),
    ]
    .into_iter()
    .find(|(form, _)| text.starts_with(form))
    .map(|(form, character)| (character, form.len()))
}

struct Tag {
    name: String,
    attributes: Vec<(String, String)>,
    closing: bool,
    /// Closed where it opens, as `<br/>`.
    empty: bool,
}

impl Tag {
    /// Reads a tag from after its `<`, and gives what follows its `>`.
    fn read(text: &str) -> Option<(Tag, &str)> {
        let (closing, text) = match text.strip_prefix('/') {
            Some(text) => (true, text),
            None => (false, text),
        };
        let (name, mut rest) = word(text)?;
        let mut tag = Tag {
            name,
            attributes: Vec::new(),
            closing,
            empty: false,
        };
        loop {
            let spaced = rest.trim_start();
            if let Some(after) = spaced.strip_prefix('>') {
                return Some((tag, after));
            }
            if let Some(after) = spaced.strip_prefix("/>") {
                tag.empty = true;
                return (!closing).then_some((tag, after));
            }
            if spaced.len() == rest.len() {
                return None;
            }
            let (name, after) = word(spaced)?;
            let after = after.trim_start().strip_prefix('=')?.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, after) = after[1..].split_once(quote)?;
            tag.attributes.push((name, value.trim().to_string()));
            rest = after;
        }
    }

    /// The style inside this tag, where `outer` is the one around it.
    fn apply(&self, outer: &Style) -> Option<Style> {
        let mut style = outer.clone();
        if !matches!(self.name.as_str(), "font" | "stroke" | "mark") && !self.attributes.is_empty()
        {
            return None;
        }
        match self.name.as_str() {
            "b" => style.face.weight = style.face.weight.max(700),
            "i" => style.face.italic = true,
            "u" => style.underline = true,
            "s" => style.strikethrough = true,
            "uc" | "uppercase" => style.caps = Caps::Upper,
            "sc" | "smallcaps" => style.caps = Caps::Small,
            "font" => self.font(&mut style)?,
            "stroke" => style.stroke = Some(self.stroke()?),
            "mark" => style.mark = Some(self.mark()?),
            _ => return None,
        }
        Some(style)
    }

    fn font(&self, style: &mut Style) -> Option<()> {
        // A family is set before a weight, whichever is written first.
        for (name, value) in &self.attributes {
            match name.as_str() {
                "face" => match Face::from_legacy(value) {
                    Some(mut face) => {
                        face.italic |= style.face.italic;
                        // The weight around it stays, unless the face named is heavier.
                        face.weight = face.weight.max(style.face.weight);
                        style.face = face;
                    }
                    None => {
                        let name: String = value.split_whitespace().collect();
                        if !crate::families::is_known(&name) {
                            return None;
                        }
                        style.face.family = Face::from_name(&name).family;
                    }
                },
                "family" => style.face.family = value.as_str().into(),
                _ => {}
            }
        }
        for (name, value) in &self.attributes {
            match name.as_str() {
                "face" | "family" => {}
                "color" => style.colour = Some(colour(value)?),
                "size" => {
                    style.size = Some(number(value).filter(|size| *size > 0.0)?);
                }
                "weight" => style.face.weight = weight(value)?,
                "transparency" => style.transparency = Some(fraction(value)?),
                _ => return None,
            }
        }
        Some(())
    }

    fn stroke(&self) -> Option<Stroke> {
        let mut stroke = Stroke {
            colour: [0.0; 3],
            width: 1.0,
            scaled: false,
            join: StrokeJoin::Round,
            transparency: 0.0,
        };
        for (name, value) in &self.attributes {
            match name.as_str() {
                "color" => stroke.colour = colour(value)?,
                "thickness" | "th" => {
                    stroke.width = number(value).filter(|width| *width >= 0.0)?;
                }
                "transparency" | "tr" => stroke.transparency = fraction(value)?,
                "joins" => {
                    stroke.join = match value.to_ascii_lowercase().as_str() {
                        "round" => StrokeJoin::Round,
                        "bevel" => StrokeJoin::Bevel,
                        "miter" => StrokeJoin::Mitre,
                        _ => return None,
                    };
                }
                "sizing" => {
                    stroke.scaled = match value.to_ascii_lowercase().as_str() {
                        "fixed" => false,
                        "scaled" => true,
                        _ => return None,
                    };
                }
                _ => return None,
            }
        }
        Some(stroke)
    }

    fn mark(&self) -> Option<Mark> {
        let mut mark = Mark {
            colour: [1.0, 1.0, 0.0],
            transparency: 0.0,
        };
        for (name, value) in &self.attributes {
            match name.as_str() {
                "color" => mark.colour = colour(value)?,
                "transparency" => mark.transparency = fraction(value)?,
                _ => return None,
            }
        }
        Some(mark)
    }
}

/// A name of letters, in small letters, and what follows it.
fn word(text: &str) -> Option<(String, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    (end > 0).then(|| (text[..end].to_ascii_lowercase(), &text[end..]))
}

fn number(value: &str) -> Option<f32> {
    value.parse().ok().filter(|number: &f32| number.is_finite())
}

fn fraction(value: &str) -> Option<f32> {
    number(value).map(|number| number.clamp(0.0, 1.0))
}

/// `#FF7800`, `#F70` or `rgb(255,125,0)`.
fn colour(value: &str) -> Option<Colour> {
    if let Some(digits) = value.strip_prefix('#') {
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let packed = u32::from_str_radix(digits, 16).ok()?;
        let part = |shift: u32, mask: u32| ((packed >> shift) & mask) as f32 / mask as f32;
        return match digits.len() {
            6 => Some([part(16, 255), part(8, 255), part(0, 255)]),
            3 => Some([part(8, 15), part(4, 15), part(0, 15)]),
            _ => None,
        };
    }
    let start = value.get(..4)?;
    if !start.eq_ignore_ascii_case("rgb(") {
        return None;
    }
    let mut parts = value[4..].strip_suffix(')')?.split(',');
    let mut next = || number(parts.next()?.trim()).map(|n| (n / 255.0).clamp(0.0, 1.0));
    let colour = [next()?, next()?, next()?];
    parts.next().is_none().then_some(colour)
}

fn weight(value: &str) -> Option<u16> {
    const NAMES: [&str; 9] = [
        "thin",
        "extralight",
        "light",
        "regular",
        "medium",
        "semibold",
        "bold",
        "extrabold",
        "heavy",
    ];
    if let Some(at) = NAMES
        .iter()
        .position(|name| name.eq_ignore_ascii_case(value))
    {
        return Some((at as u16 + 1) * 100);
    }
    value
        .parse()
        .ok()
        .filter(|number: &u16| (100..=900).contains(number) && number.is_multiple_of(100))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face() -> Face {
        Face::from_name("Montserrat")
    }

    fn read(text: &str) -> Rich {
        parse(text, &face()).unwrap_or_else(|| panic!("{text} is refused"))
    }

    fn style(text: &str) -> Style {
        read(text).spans[0].1.clone()
    }

    #[test]
    fn tags_nest_and_leave_plain_text() {
        let rich = read("a <b>bold <i>both</i></b> end");
        assert_eq!(rich.content, "a bold both end");
        let ends: Vec<_> = rich.spans.iter().map(|span| span.0).collect();
        assert_eq!(ends, [2, 7, 11, 15]);
        assert_eq!(rich.spans[1].1.face.weight, 700);
        assert!(rich.spans[2].1.face.italic && rich.spans[2].1.face.weight == 700);
        assert_eq!(rich.spans[3].1, Style::plain(&face()));
    }

    #[test]
    fn each_tag_sets_its_style() {
        assert!(style("<u>x</u>").underline);
        assert!(style("<s>x</s>").strikethrough);
        assert_eq!(style("<uc>x</uc>").caps, Caps::Upper);
        assert_eq!(style("<smallcaps>x</smallcaps>").caps, Caps::Small);
        let font = style(
            "<font color=\"rgb(255, 0,51)\" size='40' weight=\"heavy\" transparency=\"0.5\">x</font>",
        );
        assert_eq!(font.colour, Some([1.0, 0.0, 0.2]));
        assert_eq!(
            (font.size, font.face.weight, font.transparency),
            (Some(40.0), 900, Some(0.5))
        );
        assert_eq!(
            style("<font color=\"#FF0033\">x</font>").colour,
            Some([1.0, 0.0, 0.2])
        );
        assert_eq!(
            style("<font weight=\"300\" face=\"GothamBold\">x</font>").face,
            Face::new("rbxasset://fonts/families/Montserrat.json", 300, false)
        );
        assert_eq!(
            &*style("<font face=\"Press Start 2P\">x</font>").face.family,
            "rbxasset://fonts/families/PressStart2P.json"
        );
        assert_eq!(
            &*style("<font family=\"rbxasset://fonts/families/Jura.json\">x</font>")
                .face
                .family,
            "rbxasset://fonts/families/Jura.json"
        );
        let stroke = style("<stroke color=\"#00A2FF\" thickness=\"2\" transparency=\"0.25\" joins=\"miter\">x</stroke>").stroke.unwrap();
        assert_eq!((stroke.width, stroke.transparency), (2.0, 0.25));
        let mark = style("<mark color=\"#009966\" transparency=\"0\">x</mark>")
            .mark
            .unwrap();
        assert_eq!(mark.colour, [0.0, 0.6, 0.4]);
    }

    #[test]
    fn breaks_comments_and_escapes_are_read() {
        assert_eq!(read("a<br/>b<br />c<br>d").content, "a\nb\nc\nd");
        assert_eq!(read("a<!-- <b> -->b").content, "ab");
        assert_eq!(
            read("&lt;b&gt; &quot;&apos;&amp;lt; R&B &x;").content,
            "<b> \"'&lt; R&B &x;"
        );
        assert_eq!(read("").content, "");
    }

    #[test]
    fn wrong_markup_is_refused() {
        for text in [
            "<b>open",
            "</b>",
            "<b><i>x</b></i>",
            "1 < 2",
            "<blink>x</blink>",
            "<b size=\"1\">x</b>",
            "<font color=\"red\">x</font>",
            "<font color=\"#12345\">x</font>",
            "<font size=12>x</font>",
            "<font size=\"big\">x</font>",
            "<font weight=\"950\">x</font>",
            "<font face=\"No Such Font\">x</font>",
            "<font shadow=\"1\">x</font>",
            "<!-- open",
            "<b",
            "<",
        ] {
            assert_eq!(parse(text, &face()), None, "{text}");
        }
    }
}
