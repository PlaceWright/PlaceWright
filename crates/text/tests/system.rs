//! Words in the scripts no font of ours has, with stand-ins for a player's system.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use placewright_text::{
    Align, DrawText, Face, FontWish, Fonts, GlyphImage, Look, Request, StrokeJoin, SystemFont,
    SystemFonts, TextLayout,
};

fn read(name: &str) -> Vec<u8> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    std::fs::read(folder.join(name)).unwrap()
}

/// Lays out until no font of ours is on its way.
fn layout(fonts: &mut Fonts, request: &Request) -> TextLayout {
    loop {
        let layout = fonts.layout(request);
        let boxes = layout.glyphs.iter().any(|glyph| glyph.key.is_missing());
        assert!(!(layout.pending && boxes), "a box is shown early");
        let before = fonts.generation();
        for id in fonts.take_wanted() {
            let name = id.strip_prefix("placewright://fonts/").unwrap();
            fonts.supply(&id, Rc::from(read(name))).unwrap();
        }
        if fonts.generation() == before {
            return layout;
        }
    }
}

fn lines(layout: &TextLayout) -> Vec<&str> {
    let lines = layout.lines.iter();
    lines
        .map(|line| layout.content[line.start..line.end].trim_end())
        .collect()
}

fn boxes(layout: &TextLayout) -> usize {
    let glyphs = layout.glyphs.iter();
    glyphs.filter(|glyph| glyph.key.is_missing()).count()
}

/// A system whose one font has Devanagari. It answers when it is told to.
#[derive(Clone, Default)]
struct Finder(Rc<RefCell<Asked>>);

#[derive(Default)]
struct Asked {
    wishes: Vec<FontWish>,
    told: usize,
    answers: bool,
}

impl SystemFonts for Finder {
    fn look_for(&mut self, wish: FontWish) {
        self.0.borrow_mut().wishes.push(wish);
    }

    fn found(&mut self) -> Vec<(FontWish, Option<SystemFont>)> {
        let mut asked = self.0.borrow_mut();
        if !asked.answers {
            return Vec::new();
        }
        let new = asked.wishes[asked.told..].to_vec();
        asked.told = asked.wishes.len();
        let font = |wish: &FontWish| {
            let font = SystemFont {
                name: "Kalam.ttf#0".to_owned(),
                data: Arc::new(read("Kalam.ttf")),
                index: 0,
                weight: 400,
                italic: false,
            };
            // For Thai it names one that cannot be read, and for Lao one that lacks it.
            match wish.text.chars().next()? {
                '\u{900}'..='\u{97f}' | '\u{e80}'..='\u{eff}' => Some(font),
                '\u{e00}'..='\u{e7f}' => Some(SystemFont {
                    name: "broken".to_owned(),
                    data: Arc::new(b"no font".to_vec()),
                    ..font
                }),
                _ => None,
            }
        };
        let found = new.into_iter().map(|wish| {
            let font = font(&wish);
            (wish, font)
        });
        found.collect()
    }
}

#[test]
fn a_font_of_the_systems_is_found_once_for_what_ours_lack_and_moves_no_line() {
    let finder = Finder::default();
    let mut fonts = Fonts::new();
    fonts.find_system_fonts_with(Box::new(finder.clone()));
    let face = Face::from_name("GothamSSm");
    let plain = layout(&mut fonts, &Request::new("Hello", &face, 40.0));
    assert!(finder.0.borrow().wishes.is_empty(), "nothing is lacking");

    // While it looks, the words take room and no box is drawn.
    let waiting = layout(&mut fonts, &Request::new("Hi हिन्दी भाषा", &face, 40.0));
    assert!(waiting.pending && waiting.size[0] > 60.0);
    assert_eq!(waiting.glyphs.len(), "Hi  ".len());
    assert_eq!(finder.0.borrow().wishes.len(), 1, "one look for a script");

    finder.0.borrow_mut().answers = true;
    let found = layout(&mut fonts, &Request::new("Hi हिन्दी भाषा", &face, 40.0));
    assert!(!found.pending && found.glyphs.len() > 6);
    assert_eq!(boxes(&found), 0);
    assert_eq!(found.size[1], plain.size[1]);
    assert!(found
        .glyphs
        .iter()
        .all(|glyph| (glyph.y - plain.glyphs[0].y).abs() < 20.0));
    assert_eq!(found.glyphs[0].y, plain.glyphs[0].y);
    layout(&mut fonts, &Request::new("नमस्ते", &face, 20.0));
    assert_eq!(finder.0.borrow().wishes.len(), 1, "it has the others too");

    // Bold is asked for as bold, and made where the system has none.
    let bold = Face::new("rbxasset://fonts/families/GothamSSm.json", 700, false);
    let heavy = layout(&mut fonts, &Request::new("हिन्दी", &bold, 40.0));
    assert_eq!(finder.0.borrow().wishes[1].weight, 700);
    let light = layout(&mut fonts, &Request::new("हिन्दी", &face, 40.0));
    let ink = |fonts: &mut Fonts, text: &TextLayout| -> u32 {
        let image = fonts.raster(&text.glyphs[0].key);
        image.coverage.iter().map(|part| u32::from(*part)).sum()
    };
    assert!(ink(&mut fonts, &heavy) > ink(&mut fonts, &light));
}

#[test]
fn what_the_system_has_no_font_for_is_a_box_and_is_not_looked_for_again() {
    let finder = Finder::default();
    finder.0.borrow_mut().answers = true;
    let mut fonts = Fonts::new();
    fonts.find_system_fonts_with(Box::new(finder.clone()));
    let face = Face::from_name("GothamSSm");
    for text in ["ไ", "ລ", "\u{13000}"] {
        for _ in 0..3 {
            let text = layout(&mut fonts, &Request::new(text, &face, 20.0));
            assert_eq!((text.pending, boxes(&text)), (false, 1));
        }
    }
    assert_eq!(finder.0.borrow().wishes.len(), 3);
    // Nor is what only its own font can draw, or an emoji.
    for text in ["\u{e000}", "\u{1f600}"] {
        let text = layout(&mut fonts, &Request::new(text, &face, 20.0));
        assert!(!text.pending);
    }
    assert_eq!(finder.0.borrow().wishes.len(), 3);
}

/// A browser: every character is half an em wide, and words are two characters long.
#[derive(Clone, Default)]
struct Browser(Rc<RefCell<Vec<String>>>);

impl DrawText for Browser {
    fn measure(&mut self, _: &str, ends: &[usize], _: &Look) -> Vec<f32> {
        (1..=ends.len()).map(|count| count as f32 * 0.5).collect()
    }

    fn draw(
        &mut self,
        text: &str,
        look: &Look,
        em: f32,
        _: f32,
        (stroke, join): (f32, StrokeJoin),
    ) -> GlyphImage {
        self.0.borrow_mut().push(format!(
            "{text} {} {} {} {} {em:.1} {stroke} {join:?}",
            look.language, look.weight, look.italic, look.right_to_left
        ));
        GlyphImage {
            left: 0,
            top: -4,
            width: 2,
            height: 4,
            coverage: vec![255; 8],
        }
    }

    fn words(&mut self, text: &str) -> Option<Vec<usize>> {
        Some(text.char_indices().step_by(2).map(|(at, _)| at).collect())
    }
}

fn browser() -> (Fonts, Browser) {
    let (mut fonts, browser) = (Fonts::new(), Browser::default());
    fonts.draw_text_with(Box::new(browser.clone()));
    (fonts, browser)
}

#[test]
fn a_browser_draws_what_ours_lack_at_the_size_roblox_does() {
    let (mut fonts, browser) = browser();
    let face = Face::from_name("GothamSSm");
    let width = |fonts: &mut Fonts, text| layout(fonts, &Request::new(text, &face, 100.0)).size;
    // Ten letters half an em wide, of an em that is smaller for Chinese than for Thai.
    assert_eq!(width(&mut fonts, "漢漢漢漢漢漢漢漢漢漢"), [341.0, 100.0]);
    assert_eq!(width(&mut fonts, "กกกกกกกกกก"), [369.0, 100.0]);

    let (bold, italic) = (
        Face::new("rbxasset://fonts/families/GothamSSm.json", 700, false),
        Face::new("rbxasset://fonts/families/GothamSSm.json", 400, true),
    );
    fonts.set_language("ja");
    for (text, face, stroke) in [
        ("直", &face, 0.0),
        ("직", &bold, 2.0),
        ("مرحبا", &italic, 0.0),
    ] {
        let text = layout(&mut fonts, &Request::new(text, face, 14.48));
        assert_eq!(text.glyphs.len(), 1);
        let key = text.glyphs[0].key.stroked(stroke).joined(StrokeJoin::Mitre);
        assert_eq!(fonts.raster(&key).coverage.len(), 8);
    }
    let drawn = browser.0.borrow();
    assert!(
        drawn[0].starts_with("直 ja 400 false false 1") && drawn[0].ends_with(" 0 Round"),
        "{drawn:?}"
    );
    assert!(drawn[1].starts_with("직 ko 700 false false 1") && drawn[1].ends_with(" 2 Mitre"));
    assert!(drawn[2].starts_with("مرحبا ja 400 true true 1"));
}

#[test]
fn a_line_of_several_scripts_keeps_its_order_and_its_height() {
    let (mut fonts, _) = browser();
    let face = Face::from_name("GothamSSm");
    let plain = layout(&mut fonts, &Request::new("Score", &face, 30.0));
    let text = "Score 漢字 ab مرحبا بك cd ไทย";
    let mixed = layout(&mut fonts, &Request::new(text, &face, 30.0));
    assert_eq!((mixed.size[1], mixed.lines.len()), (plain.size[1], 1));
    assert_eq!(boxes(&mixed), 0);
    let baseline = plain.glyphs[0].y;
    assert!(mixed.glyphs.iter().all(|glyph| glyph.y == baseline));
    let at = |part: &str| mixed.caret(text.find(part).unwrap()).x;
    assert!(at("Score") < at("漢") && at("漢") < at("字") && at("字") < at("ab"));
    // The Arabic words run from the right, between the Latin ones.
    assert!(at("ab") < at("بك") && at("بك") < at("مرحبا") && at("مرحبا") <= at("cd"));
    assert!(at("cd") < at("ไ"));
}

#[test]
fn a_caret_stands_between_the_letters_of_a_word_drawn_as_one() {
    let (mut fonts, _) = browser();
    let face = Face::from_name("GothamSSm");
    let word = "مرحبا";
    let text = layout(&mut fonts, &Request::new(word, &face, 27.24));
    assert_eq!(text.glyphs.len(), 1);
    let places: Vec<f32> = (word.char_indices().map(|(at, _)| at))
        .chain([word.len()])
        .map(|at| text.caret(at).x)
        .collect();
    for pair in places.windows(2) {
        assert!((pair[0] - pair[1] - 10.0).abs() < 1.0, "{places:?}");
    }
    for (at, _) in word.char_indices() {
        let caret = text.caret(at);
        assert_eq!(text.offset_at(caret.x, caret.y + 5.0), at);
    }
}

#[test]
fn words_with_no_spaces_between_them_break_where_one_starts() {
    let (mut fonts, _) = browser();
    let face = Face::from_name("GothamSSm");
    let wrapped = |text, width| Request {
        bounds: Some([width, f32::INFINITY]),
        wrapped: true,
        x_align: Align::Start,
        ..Request::new(text, &face, 27.24)
    };
    // A letter is 10 pixels wide, and the stand-in's words two letters.
    let text = layout(&mut fonts, &wrapped("กขคงจฉ", 35.0));
    assert_eq!(lines(&text), ["กข", "คง", "จฉ"]);
    // Chinese may break anywhere, but not before its full stop.
    let text = layout(&mut fonts, &wrapped("漢字漢字。", 41.0));
    assert!(lines(&text).iter().all(|line| !line.starts_with('。')));
    assert!(text.lines.len() > 1);
    // However narrow the box is, a vowel stays with its letter and a stack is whole.
    let text = layout(&mut fonts, &wrapped("မာက္ကာ", 1.0));
    assert_eq!(lines(&text), ["မာ", "က္ကာ"]);
}

#[test]
fn with_no_browser_a_model_tells_thai_words_apart() {
    let mut fonts = Fonts::new();
    let face = Face::from_name("GothamSSm");
    let text = "สวัสดีชาวโลกทุกคน";
    let request = Request {
        bounds: Some([1.0, f32::INFINITY]),
        wrapped: true,
        ..Request::new(text, &face, 20.0)
    };
    // One word at a time, so that none is too long for the line but by itself.
    let whole = layout(&mut fonts, &Request::new("สวัสดี", &face, 20.0)).size[0];
    let request = Request {
        bounds: Some([whole + 1.0, f32::INFINITY]),
        ..request
    };
    let text = layout(&mut fonts, &request);
    let lines = lines(&text);
    assert_eq!(lines[0], "สวัสดี");
    let starts = ["ชาว", "โลก", "ทุก", "คน"];
    assert!(
        lines[1..]
            .iter()
            .all(|line| starts.iter().any(|start| line.starts_with(start))),
        "{lines:?}"
    );
}
