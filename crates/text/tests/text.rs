//! Laying out text in the engine's own fonts, read from `assets/fonts`.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::path::PathBuf;
use std::rc::Rc;

use placewright_text::{
    family_names, Align, Direction, Face, Fonts, GlyphImage, RectKind, Request, TextLayout,
    Truncate, FONT_FILES,
};

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts")
}

fn read(id: &str) -> Rc<[u8]> {
    let name = id.strip_prefix("placewright://fonts/").unwrap();
    Rc::from(std::fs::read(folder().join(name)).unwrap())
}

fn supply_wanted(fonts: &mut Fonts) {
    for id in fonts.take_wanted() {
        let bytes = read(&id);
        fonts.supply(&id, bytes).unwrap();
    }
}

/// Lays out until every font it needs has come.
fn layout(fonts: &mut Fonts, request: &Request) -> TextLayout {
    loop {
        let layout = fonts.layout(request);
        let before = fonts.generation();
        supply_wanted(fonts);
        if fonts.generation() == before {
            return layout;
        }
    }
}

fn gotham() -> Face {
    Face::from_name("GothamSSm")
}

fn lines(layout: &TextLayout) -> Vec<&str> {
    layout
        .lines
        .iter()
        .map(|line| &layout.content[line.start..line.end])
        .collect()
}

fn wrap<'a>(text: &'a str, face: &'a Face, width: f32) -> Request<'a> {
    Request {
        bounds: Some([width, f32::INFINITY]),
        wrapped: true,
        ..Request::new(text, face, 20.0)
    }
}

fn width(fonts: &mut Fonts, text: &str) -> f32 {
    layout(fonts, &Request::new(text, &gotham(), 20.0)).size[0]
}

#[test]
fn every_font_file_is_there_with_its_licence_and_reads() {
    let mut total = 0;
    for file in FONT_FILES {
        let bytes = std::fs::read(folder().join(file.name)).unwrap();
        total += bytes.len();
        let mut fonts = Fonts::new();
        fonts.supply(file.id, Rc::from(bytes)).unwrap();
        let base = file.name.split(['-', '.']).next().unwrap();
        assert!(
            ["OFL", "LICENSE"]
                .iter()
                .any(|kind| folder().join(format!("{base}-{kind}.txt")).exists()),
            "{base} has no licence"
        );
    }
    assert!(total < 11_500_000, "{total}");
    let listed = FONT_FILES.len();
    let there = std::fs::read_dir(folder()).unwrap().flatten();
    let there = there.filter(|entry| entry.path().extension().is_some_and(|e| e == "ttf"));
    assert_eq!(there.count(), listed);
}

/// Every family Roblox's public reference for `Font` lists, with the weights its
/// samples show, and the two that only `Enum.Font.Legacy` and older places name.
const DOCUMENTED: [(&str, &[u16]); 42] = [
    ("AccanthisADFStd", &[400]),
    ("AmaticSC", &[400, 700]),
    ("Arimo", &[400, 500, 600, 700]),
    ("Balthazar", &[400]),
    ("Bangers", &[400]),
    ("BuilderExtended", &[300, 400, 600, 700, 800]),
    ("BuilderMono", &[300, 400, 700]),
    ("BuilderSans", &[100, 300, 400, 500, 600, 700, 800]),
    ("ComicNeueAngular", &[700]),
    ("Creepster", &[400]),
    ("DenkOne", &[400]),
    ("Fondamento", &[400]),
    ("FredokaOne", &[400]),
    (
        "GrenzeGotisch",
        &[100, 200, 300, 400, 500, 600, 700, 800, 900],
    ),
    ("Guru", &[400]),
    ("HighwayGothic", &[400]),
    ("Inconsolata", &[200, 300, 400, 500, 600, 700, 800, 900]),
    ("IndieFlower", &[400]),
    ("JosefinSans", &[100, 200, 300, 400, 500, 600, 700]),
    ("Jura", &[300, 400, 500, 600, 700]),
    ("Kalam", &[300, 400, 700]),
    ("LuckiestGuy", &[400]),
    ("Merriweather", &[300, 400, 700, 900]),
    ("Michroma", &[400]),
    ("Montserrat", &[100, 200, 300, 400, 500, 600, 700, 900]),
    ("Nunito", &[200, 300, 400, 600, 700, 800, 900]),
    ("Oswald", &[200, 300, 400, 500, 600, 700]),
    ("PatrickHand", &[400]),
    ("PermanentMarker", &[400]),
    ("PressStart2P", &[400]),
    ("Roboto", &[100, 300, 400, 500, 700, 900]),
    ("RobotoCondensed", &[300, 400, 700]),
    ("RobotoMono", &[100, 200, 300, 400, 500, 600, 700]),
    ("RomanAntique", &[400]),
    ("Sarpanch", &[400, 500, 600, 700, 800, 900]),
    ("SourceSansPro", &[200, 300, 400, 600, 700, 900]),
    ("SpecialElite", &[400]),
    ("TitilliumWeb", &[200, 300, 400, 600, 700, 900]),
    ("Ubuntu", &[300, 400, 500, 700]),
    ("Zekton", &[400]),
    ("LegacyArial", &[400]),
    ("GothamSSm", &[400, 500, 700, 900]),
];

/// The family a face names, which must be one the engine has a font for on purpose.
fn known_family(face: &Face) -> &str {
    let name = face.family.strip_prefix("rbxasset://fonts/families/");
    let name = name.and_then(|name| name.strip_suffix(".json")).unwrap();
    assert!(family_names().any(|known| known == name), "{name}");
    name
}

#[test]
fn every_item_of_the_font_enum_has_a_font_of_its_own() {
    let database = rbx_reflection_database::get_bundled();
    let items = &database.enums["Font"].items;
    assert!(items.len() > 45);
    for item in items.keys() {
        match Face::from_legacy(item) {
            Some(face) => {
                let name = known_family(&face);
                let weights = DOCUMENTED.iter().find(|family| family.0 == name).unwrap().1;
                // Comic Neue Angular is bold alone, whatever is asked of it.
                assert!(
                    weights.contains(&face.weight) || name == "ComicNeueAngular",
                    "{item}"
                );
            }
            None => assert_eq!(*item, "Unknown"),
        }
    }
}

#[test]
fn every_documented_family_and_weight_has_a_font_and_asks_for_no_other() {
    let ascii: String = (' '..='~').collect();
    for (name, weights) in DOCUMENTED {
        let mut looks = Vec::new();
        for weight in weights {
            for italic in [false, true] {
                let mut face = Face::from_name(name);
                face.weight = *weight;
                face.italic = italic;
                known_family(&face);
                // A page of plain Latin text fetches the one file its face needs.
                let mut fonts = Fonts::new();
                let request = Request::new(&ascii, &face, 20.0);
                fonts.layout(&request);
                let wanted = fonts.take_wanted();
                assert_eq!(wanted.len(), 1, "{name}");
                fonts.supply(&wanted[0], read(&wanted[0])).unwrap();
                let text = fonts.layout(&request);
                assert_eq!(fonts.take_wanted(), [], "{name} {weight}");
                assert!(!text.pending);
                if !italic {
                    looks.push(text.glyphs[40].key);
                }
            }
        }
        // Each weight is its own, but for the two families no open font has all of.
        let count = looks.len();
        looks.dedup();
        let missing = match name {
            "BuilderSans" => 2,
            "Ubuntu" => 1,
            _ => 0,
        };
        assert_eq!(looks.len(), count - missing, "{name}");
    }
}

#[test]
fn every_family_has_a_line_as_tall_as_its_size_and_letters() {
    let mut fonts = Fonts::new();
    for name in family_names() {
        for (weight, italic) in [(400, false), (700, true)] {
            let face = Face::new(
                &format!("rbxasset://fonts/families/{name}.json"),
                weight,
                italic,
            );
            let layout = layout(&mut fonts, &Request::new("Ag 12", &face, 32.0));
            assert!((layout.size[1] - 32.0).abs() < 0.01, "{name}");
            assert_eq!(layout.glyphs.len(), 5, "{name}");
            let image = fonts.raster(&layout.glyphs[0].key);
            assert!(image.height > 8 && image.height < 32, "{name}");
        }
    }
}

#[test]
fn text_waits_for_its_font_by_estimate_and_names_it_once() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let request = Request::new("Hello", &face, 20.0);
    let estimate = fonts.layout(&request);
    assert!(estimate.pending && estimate.glyphs.is_empty());
    assert_eq!(estimate.size[1], 20.0);
    fonts.layout(&request);
    let wanted = fonts.take_wanted();
    assert_eq!(wanted.len(), 1);
    assert_eq!(&*wanted[0], "placewright://fonts/Montserrat.ttf");
    fonts.layout(&request);
    assert!(fonts.take_wanted().is_empty());
    let bytes = std::fs::read(folder().join("Montserrat.ttf")).unwrap();
    fonts.supply(&wanted[0], Rc::from(bytes)).unwrap();
    assert_eq!(fonts.generation(), 1);
    let real = fonts.layout(&request);
    assert!(!real.pending);
    assert_eq!(real.glyphs.len(), 5);
    assert!((real.size[0] / estimate.size[0] - 1.0).abs() < 0.25);
}

#[test]
fn a_games_own_font_family_is_drawn_with_its_nearest_face() {
    let mut fonts = Fonts::new();
    let file = |name: &str| read(&format!("placewright://fonts/{name}"));
    let face = |weight, italic| Face::new("rbxassetid://9", weight, italic);
    let (plain, bold, slanted) = (face(400, false), face(800, false), face(400, true));
    let waiting = fonts.layout(&Request::new("Hello", &plain, 20.0));
    assert!(waiting.pending && waiting.glyphs.is_empty());
    assert_eq!(fonts.take_wanted(), ["rbxassetid://9".into()]);
    let family = "placewright-font-family 1\nface 400 normal rbxassetid://10\n\
                  face 700 normal rbxassetid://11\n";
    fonts
        .supply("rbxassetid://9", Rc::from(family.as_bytes()))
        .unwrap();

    // Each face's file is asked for as text first needs it.
    assert!(fonts.layout(&Request::new("Hello", &plain, 20.0)).pending);
    assert_eq!(fonts.take_wanted(), ["rbxassetid://10".into()]);
    fonts
        .supply("rbxassetid://10", file("Nobile-Regular.ttf"))
        .unwrap();
    let regular = fonts.layout(&Request::new("Hello", &plain, 20.0));
    assert_eq!((regular.pending, regular.glyphs.len()), (false, 5));
    // It is the file the engine draws Ubuntu with, so its words are as wide.
    let ubuntu = Face::from_name("Ubuntu");
    let ours = layout(&mut fonts, &Request::new("Hello", &ubuntu, 20.0));
    assert!((regular.size[0] / ours.size[0] - 1.0).abs() < 0.2);
    assert!(!fonts.layout(&Request::new("Hello", &slanted, 20.0)).pending);
    assert!(fonts.layout(&Request::new("Hello", &bold, 20.0)).pending);
    assert_eq!(fonts.take_wanted(), ["rbxassetid://11".into()]);
    // A face that cannot be had is drawn as an unknown family is.
    fonts.refuse("rbxassetid://11");
    let stood_in = layout(&mut fonts, &Request::new("Hello", &bold, 20.0));
    assert_eq!((stood_in.pending, stood_in.glyphs.len()), (false, 5));

    // A font file by itself is a family of one face, and a family may not come.
    for (id, bytes) in [
        ("rbxassetid://12", Some(file("Bangers.ttf"))),
        ("rbxassetid://13", None),
        ("rbxassetid://14", Some(Rc::from(&b"nothing"[..]))),
    ] {
        let face = Face::new(id, 400, false);
        assert!(fonts.layout(&Request::new("Hello", &face, 20.0)).pending);
        assert_eq!(fonts.take_wanted(), [id.into()]);
        match bytes {
            Some(bytes) => assert_eq!(fonts.supply(id, bytes).is_ok(), id.ends_with('2')),
            None => fonts.refuse(id),
        }
        let text = layout(&mut fonts, &Request::new("Hello", &face, 20.0));
        assert_eq!((text.pending, text.glyphs.len()), (false, 5), "{id}");
        assert!(fonts.raster(&text.glyphs[0].key).height > 5);
    }
}

#[test]
fn a_font_that_cannot_be_had_is_stood_in_for() {
    let mut fonts = Fonts::new();
    let mono = Face::from_name("RobotoMono");
    layout(&mut fonts, &Request::new("a", &mono, 20.0));
    let face = gotham();
    fonts.layout(&Request::new("Hello", &face, 20.0));
    let id = fonts.take_wanted().remove(0);
    assert!(fonts.supply(&id, Rc::from(&b"not a font"[..])).is_err());
    let stood_in = fonts.layout(&Request::new("Hello", &face, 20.0));
    assert!(!stood_in.pending);
    assert_eq!(stood_in.glyphs.len(), 5);
    assert!(fonts.take_wanted().is_empty());
    assert!(fonts
        .supply("placewright://fonts/none.ttf", Rc::from(&b""[..]))
        .is_err());
}

#[test]
fn lines_break_at_spaces_which_take_no_room() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let limit = width(&mut fonts, "The quick");
    let text = layout(&mut fonts, &wrap("The quick   brown it", &face, limit));
    assert_eq!(lines(&text), ["The quick   ", "brown it"]);
    assert!((text.lines[0].width - limit).abs() < 0.01);
    assert!(text.lines[0].wrapped && !text.lines[1].wrapped);
    assert_eq!(text.size[1], 40.0);
    assert!(text.fits);
}

#[test]
fn a_word_longer_than_its_line_is_split_and_newlines_break() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let limit = width(&mut fonts, "abcdef") + 1.0;
    let text = layout(&mut fonts, &wrap("abcdefghij", &face, limit));
    assert_eq!(text.lines.len(), 2);
    assert_eq!(lines(&text).concat(), "abcdefghij");
    let text = layout(&mut fonts, &wrap("ab abcdefghij", &face, limit));
    assert_eq!(lines(&text)[0], "ab ");
    let text = layout(&mut fonts, &Request::new("a\r\n\nb\n", &face, 20.0));
    assert_eq!(lines(&text), ["a", "", "b", ""]);
    assert_eq!(text.size[1], 80.0);
    // A width too small for any letter still ends.
    let text = layout(&mut fonts, &wrap("abc d", &face, 0.0));
    assert_eq!(lines(&text), ["a", "b", "c ", "d"]);
    assert!(!text.fits);
}

#[test]
fn chinese_breaks_anywhere_but_before_its_stops() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let one = width(&mut fonts, "漢");
    let text = layout(&mut fonts, &wrap("漢字漢字。漢", &face, one * 4.2));
    assert_eq!(lines(&text), ["漢字漢", "字。漢"]);
}

#[test]
fn text_without_a_box_or_wrapping_is_one_line() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let request = Request {
        bounds: Some([10.0, 20.0]),
        ..Request::new("One long line of text", &face, 20.0)
    };
    let text = layout(&mut fonts, &request);
    assert_eq!(text.lines.len(), 1);
    assert!(text.size[0] > 100.0 && !text.fits);
    let empty = layout(&mut fonts, &Request::new("", &face, 20.0));
    assert_eq!(empty.size, [0.0, 20.0]);
    assert_eq!(empty.lines.len(), 1);
}

#[test]
fn text_aligns_in_its_box_and_lines_spread_by_the_line_height() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let request = Request {
        bounds: Some([200.0, 100.0]),
        x_align: Align::End,
        y_align: Align::Centre,
        line_height: 1.5,
        ..Request::new("ab\nabc", &face, 20.0)
    };
    let text = layout(&mut fonts, &request);
    assert_eq!(text.size[1], 50.0);
    for line in &text.lines {
        assert!((line.x + line.width - 200.0).abs() < 0.01);
    }
    assert!((text.lines[0].y - 25.0).abs() <= 0.5);
    assert!((text.lines[1].y - 55.0).abs() <= 0.5);
    for glyph in &text.glyphs {
        assert_eq!((glyph.x.fract(), glyph.y.fract()), (0.0, 0.0));
    }
    let centred = layout(
        &mut fonts,
        &Request {
            x_align: Align::Centre,
            ..request
        },
    );
    let line = &centred.lines[0];
    assert!((line.x * 2.0 + line.width - 200.0).abs() < 0.01);
}

#[test]
fn lines_below_a_wrapped_box_are_left_out() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let request = Request {
        bounds: Some([60.0, 45.0]),
        ..wrap("one two three four five", &face, 60.0)
    };
    let text = layout(&mut fonts, &request);
    assert_eq!(text.lines.len(), 2);
    assert!(!text.fits);
    assert_eq!(text.size[1], 40.0);
}

#[test]
fn text_too_long_ends_in_dots() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let limit = width(&mut fonts, "Long text is trunc...");
    let request = |truncate| Request {
        bounds: Some([limit, 20.0]),
        truncate,
        ..Request::new("Long text is truncated at the end", &face, 20.0)
    };
    let at_end = layout(&mut fonts, &request(Truncate::AtEnd));
    assert_eq!(lines(&at_end), ["Long text is"]);
    assert_eq!(at_end.glyphs.len(), 12 + 3);
    assert!(!at_end.fits && at_end.size[0] <= limit);
    let split = layout(&mut fonts, &request(Truncate::SplitWord));
    assert_eq!(lines(&split), ["Long text is trunc"]);
    let whole = width(&mut fonts, "Long text is truncated at the end");
    let fits = Request {
        bounds: Some([whole, 20.0]),
        ..request(Truncate::AtEnd)
    };
    let fits = layout(&mut fonts, &fits);
    assert!(fits.fits && fits.glyphs.len() == 33);
    // One word is split in either way, and a wrapped text's last line has the dots.
    let word = Request {
        text: "Incomprehensibilities",
        ..request(Truncate::AtEnd)
    };
    let word = layout(
        &mut fonts,
        &Request {
            bounds: Some([80.0, 20.0]),
            ..word
        },
    );
    assert!(lines(&word)[0].len() > 2 && word.size[0] <= 80.0);
    let wrapped = Request {
        bounds: Some([limit, 40.0]),
        wrapped: true,
        text: "Long text is truncated at the end of the second line",
        ..request(Truncate::AtEnd)
    };
    let wrapped = layout(&mut fonts, &wrapped);
    assert_eq!(wrapped.lines.len(), 2);
    assert!(wrapped.size[0] <= limit);
    let last = wrapped.lines[1].baseline;
    assert_eq!(wrapped.glyphs.last().unwrap().y, last);
}

#[test]
fn scaled_text_is_the_largest_whole_size_that_fits() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let request = Request {
        bounds: Some([300.0, 60.0]),
        scaled: Some((1.0, 100.0)),
        ..Request::new("Play now", &face, 14.0)
    };
    let text = layout(&mut fonts, &request);
    assert!(text.fits);
    assert_eq!(text.text_size, 60.0);
    let narrow = Request {
        bounds: Some([100.0, 100.0]),
        ..request
    };
    let text = layout(&mut fonts, &narrow);
    assert!(text.fits && text.text_size.fract() == 0.0);
    let larger = Request {
        scaled: None,
        wrapped: true,
        size: text.text_size + 1.0,
        ..narrow
    };
    let larger = layout(&mut fonts, &larger);
    assert!(!larger.fits || larger.lines.len() > 2, "{}", text.text_size);
    let capped = Request {
        scaled: Some((1.0, 24.0)),
        ..request
    };
    assert_eq!(layout(&mut fonts, &capped).text_size, 24.0);
    let tiny = Request {
        bounds: Some([5.0, 5.0]),
        scaled: Some((9.0, 24.0)),
        ..request
    };
    let tiny = layout(&mut fonts, &tiny);
    assert!(tiny.text_size == 9.0 && !tiny.fits);
}

#[test]
fn rich_text_sets_styles_and_wrong_markup_is_shown() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let rich = |text| Request {
        rich: true,
        ..Request::new(text, &face, 20.0)
    };
    let text = layout(
        &mut fonts,
        &rich("a<font color=\"#FF0000\"><b>b</b></font><u>c d</u> <mark>e</mark><s>f</s>"),
    );
    assert_eq!(&*text.content, "abc d ef");
    assert_eq!(text.glyphs[0].colour, None);
    assert_eq!(text.glyphs[1].colour, Some([1.0, 0.0, 0.0]));
    assert_ne!(text.glyphs[0].key, text.glyphs[1].key);
    let kinds: Vec<_> = text.rects.iter().map(|rect| rect.kind).collect();
    assert_eq!(
        kinds,
        [RectKind::Underline, RectKind::Mark, RectKind::Strikethrough]
    );
    let baseline = text.lines[0].baseline;
    assert!(text.rects[0].y > baseline && text.rects[2].y < baseline);
    assert!(text.rects.iter().all(|rect| rect.y.fract() == 0.0));
    let wrong = layout(&mut fonts, &rich("<b>open"));
    assert_eq!(&*wrong.content, "<b>open");
    assert_eq!(wrong.glyphs.len(), 7);
    let sized = layout(&mut fonts, &rich("a <font size=\"40\">b</font>\nc"));
    assert!((sized.size[1] - 60.0).abs() < 0.01);
    // Capitals are drawn, and the content keeps its letters.
    let capitals = layout(&mut fonts, &rich("<uc>straße</uc>"));
    assert_eq!(&*capitals.content, "straße");
    let expected = width(&mut fonts, "STRASSE");
    assert!((capitals.size[0] - expected).abs() < 0.01);
    let small = layout(&mut fonts, &rich("<sc>Abc</sc>"));
    assert!(small.size[0] < width(&mut fonts, "ABC"));
    let stroke = layout(&mut fonts, &rich("<stroke thickness=\"2\">x</stroke>"));
    assert_eq!(stroke.glyphs[0].stroke.unwrap().width, 2.0);
}

#[test]
fn only_so_many_characters_show_and_nothing_moves() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let request = Request {
        x_align: Align::Centre,
        bounds: Some([200.0, 20.0]),
        ..Request::new("Hello world", &face, 20.0)
    };
    let whole = layout(&mut fonts, &request);
    let part = layout(
        &mut fonts,
        &Request {
            max_graphemes: Some(4),
            ..request
        },
    );
    assert_eq!(part.size, whole.size);
    assert_eq!(part.glyphs, whole.glyphs[..4]);
}

#[test]
fn a_missing_character_is_drawn_from_another_font() {
    let mut fonts = Fonts::new();
    let face = gotham();
    // Montserrat has no Hebrew; Arimo has.
    let text = layout(&mut fonts, &Request::new("a\u{5d0}", &face, 20.0));
    assert_eq!(text.glyphs.len(), 2);
    assert!(text.lines[0].height == 20.0);
    for glyph in &text.glyphs {
        assert!(fonts.raster(&glyph.key).coverage.iter().any(|c| *c > 200));
    }
}

#[test]
fn right_to_left_text_runs_from_the_right() {
    let mut fonts = Fonts::new();
    let face = Face::from_name("Arimo");
    let hebrew = "\u{5d0}\u{5d1}\u{5d2} abc";
    let text = layout(&mut fonts, &Request::new(hebrew, &face, 20.0));
    // The first letter's caret is at the right, and the Latin word is left of it and
    // runs to the right.
    let at = |offset: usize| text.caret(offset).x;
    assert!((at(0) - text.size[0]).abs() < 0.01);
    assert!(at(2) < at(0) && at(7) < at(4) && at(8) > at(7));
    let forced = layout(
        &mut fonts,
        &Request {
            direction: Direction::LeftToRight,
            ..Request::new(hebrew, &face, 20.0)
        },
    );
    assert!(forced.caret(8).x > forced.caret(0).x);
    let punctuated = layout(
        &mut fonts,
        &Request {
            direction: Direction::RightToLeft,
            ..Request::new("abc.", &face, 20.0)
        },
    );
    assert!(punctuated.caret(3).x < 6.0);
}

#[test]
fn a_caret_goes_to_each_character_and_back() {
    let mut fonts = Fonts::new();
    let face = gotham();
    for (text, limit) in [
        ("", 100.0),
        ("Hello", 1000.0),
        ("first line of some\nmore text\n", 80.0),
        ("abcdefghijklmnopqrst", 60.0),
        ("e\u{301}a \u{5d0}\u{5d1} b", 1000.0),
        ("office fi", 1000.0),
        ("\n\n", 100.0),
    ] {
        let laid = layout(&mut fonts, &wrap(text, &face, limit));
        let mut places: Vec<usize> = Vec::new();
        for (at, character) in text.char_indices() {
            if character != '\u{301}' {
                places.push(at);
            }
        }
        places.push(text.len());
        for place in places {
            let caret = laid.caret(place);
            assert!(caret.height > 0.0);
            let back = laid.offset_at(caret.x, caret.y + caret.height / 2.0);
            let again = laid.caret(back);
            assert_eq!((again.x, again.y), (caret.x, caret.y), "{text:?} {place}");
            if !text.contains('\u{5d0}') {
                assert_eq!(back, place, "{text:?}");
            }
        }
    }
    let laid = layout(&mut fonts, &Request::new("ab\n", &face, 20.0));
    assert_eq!(laid.caret(3).y, laid.lines[1].y);
    assert_eq!(laid.caret(99), laid.caret(3));
    assert_eq!(laid.offset_at(-50.0, -50.0), 0);
    assert_eq!(laid.offset_at(500.0, 5.0), 2);
    assert_eq!(laid.offset_at(500.0, 500.0), 3);
    // Inside a character of two parts, the caret stands before it.
    let laid = layout(&mut fonts, &Request::new("ae\u{301}b", &face, 20.0));
    assert_eq!(laid.caret(2), laid.caret(1));
}

#[test]
fn a_stroke_is_larger_than_its_letter_all_round() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let text = layout(&mut fonts, &Request::new("R", &face, 40.0));
    let key = text.glyphs[0].key;
    let ink = |image: &GlyphImage| image.coverage.iter().map(|c| u32::from(*c)).sum::<u32>();
    let fill = fonts.raster(&key);
    let mut last = ink(&fill);
    for grown in [0.5, 1.0, 2.0, 4.0] {
        let stroke = fonts.raster(&key.stroked(grown));
        assert!(ink(&stroke) > last);
        last = ink(&stroke);
        assert!(stroke.left <= fill.left && stroke.top <= fill.top);
        // Nowhere is it thinner than the letter above it.
        for y in 0..fill.height as i32 {
            for x in 0..fill.width as i32 {
                let over = fill.coverage[(y * fill.width as i32 + x) as usize];
                let (sx, sy) = (x + fill.left - stroke.left, y + fill.top - stroke.top);
                assert!(stroke.coverage[(sy * stroke.width as i32 + sx) as usize] >= over);
            }
        }
    }
}

/// How long a layout takes once its font is warm.
#[test]
#[ignore = "a timing, for a release build: cargo test --release -p placewright-text --test text -- --ignored --nocapture time_a_label"]
fn time_a_label() {
    let mut fonts = Fonts::new();
    let face = gotham();
    let plain = Request {
        bounds: Some([120.0, 100.0]),
        wrapped: true,
        ..Request::new("Twenty letters here!", &face, 18.0)
    };
    let scaled = Request {
        scaled: Some((1.0, 100.0)),
        ..plain
    };
    let rich = Request {
        rich: true,
        text: "Twenty <b>letters</b> here!",
        ..plain
    };
    for (name, request) in [("plain", plain), ("scaled", scaled), ("rich", rich)] {
        let glyph = layout(&mut fonts, &request).glyphs[0];
        let start = std::time::Instant::now();
        for _ in 0..10_000 {
            std::hint::black_box(fonts.layout(&request));
        }
        println!("{name}: {:?}", start.elapsed() / 10_000);
        for key in [glyph.key, glyph.key.stroked(2.0)] {
            let start = std::time::Instant::now();
            for _ in 0..1000 {
                std::hint::black_box(fonts.raster(&key));
            }
            println!("  glyph: {:?}", start.elapsed() / 1000);
        }
    }
    let start = std::time::Instant::now();
    for number in 0..1000 {
        let text = format!("Twenty letters {number}");
        std::hint::black_box(fonts.layout(&Request::new(&text, &face, 18.0)));
    }
    println!("new text: {:?}", start.elapsed() / 1000);
}

/// Draws lines in every family to the PNG that `PLACEWRIGHT_TEXT_PNG` names, to be
/// looked at.
#[test]
#[ignore = "draws a picture for a person: PLACEWRIGHT_TEXT_PNG=<file> cargo test -p placewright-text --test text -- --ignored draw_samples"]
fn draw_samples() {
    let path = std::env::var("PLACEWRIGHT_TEXT_PNG").expect("PLACEWRIGHT_TEXT_PNG names a file");
    let (wide, tall) = (1300usize, 1860usize);
    let mut picture = vec![255u8; wide * tall * 3];
    let mut fonts = Fonts::new();
    let mut draw = |request: &Request, left: f32, top: f32, dark: bool| {
        let text = layout(&mut fonts, request);
        let mut fill = |x: i32, y: i32, colour: [f32; 3], cover: f32| {
            if (0..wide as i32).contains(&x) && (0..tall as i32).contains(&y) {
                let at = (y as usize * wide + x as usize) * 3;
                for channel in 0..3 {
                    let under = f32::from(picture[at + channel]) / 255.0;
                    let over = under + (colour[channel] - under) * cover;
                    picture[at + channel] = (over * 255.0).round() as u8;
                }
            }
        };
        let own = if dark { [1.0; 3] } else { [0.0; 3] };
        if dark {
            for y in 0..text.size[1] as i32 {
                for x in 0..text.size[0] as i32 {
                    fill(left as i32 + x, top as i32 + y, [0.1; 3], 1.0);
                }
            }
        }
        for rect in &text.rects {
            for y in 0..rect.height as i32 {
                for x in 0..rect.width as i32 {
                    fill(
                        (left + rect.x) as i32 + x,
                        (top + rect.y) as i32 + y,
                        rect.colour.unwrap_or(own),
                        1.0 - rect.transparency.unwrap_or(0.0),
                    );
                }
            }
        }
        for stroked in [true, false] {
            for glyph in &text.glyphs {
                let (key, colour, clear) = match (stroked, glyph.stroke) {
                    (true, None) => continue,
                    (true, Some(s)) => (glyph.key.stroked(s.width), s.colour, s.transparency),
                    (false, _) => (
                        glyph.key,
                        glyph.colour.unwrap_or(own),
                        glyph.transparency.unwrap_or(0.0),
                    ),
                };
                let image = fonts.raster(&key);
                for (at, cover) in image.coverage.iter().enumerate() {
                    fill(
                        (left + glyph.x) as i32 + image.left + (at as u32 % image.width) as i32,
                        (top + glyph.y) as i32 + image.top + (at as u32 / image.width) as i32,
                        colour,
                        f32::from(*cover) / 255.0 * (1.0 - clear),
                    );
                }
            }
        }
        text.size[1]
    };
    let mut top = 8.0;
    for (index, name) in family_names().enumerate() {
        let face = Face::from_name(name);
        let text = format!("{name}: Sphinx of black quartz, judge my vow 0123456789");
        let size = [14.0, 18.0, 24.0][index % 3];
        top += draw(&Request::new(&text, &face, size), 8.0, top, false) + 8.0;
    }
    let face = Face::from_name("BuilderSans");
    let mut right = 8.0;
    for size in [10.0, 12.0, 14.0, 16.0, 20.0, 28.0, 48.0] {
        let request = Request::new("Handgloves AVATo 100%", &face, size);
        right += draw(&request, 800.0, right, (size as u32).is_multiple_of(4)) + 6.0;
    }
    let gotham = Face::new("GothamSSm", 700, false);
    let rich = Request {
        rich: true,
        bounds: Some([460.0, 700.0]),
        wrapped: true,
        ..Request::new(
            "<b>Bold</b>, <i>italic</i>, <u>underlined gy</u>, <s>struck</s>, <mark>marked</mark>, \
             <sc>Small Capitals</sc>, <uc>upper</uc>, <font color=\"#0066FF\" size=\"36\">Big blue</font> \
             <font face=\"LuckiestGuy\" size=\"48\" color=\"#FFD000\"><stroke thickness=\"3\">STROKE</stroke></font> \
             <stroke color=\"#FF0000\" thickness=\"1\"><font color=\"#FFFFFF\">thin stroke</font></stroke> \
             \u{5e9}\u{5dc}\u{5d5}\u{5dd} (abc) \u{3b1}\u{3b2}\u{3b3} \u{416}\u{44f} caf\u{e9} e\u{301}",
            &gotham,
            22.0,
        )
    };
    draw(&rich, 800.0, right + 10.0, false);
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, wide as u32, tall as u32);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&picture).unwrap();
}

#[test]
fn features_choose_other_glyphs_and_a_wrong_list_none() {
    let mut fonts = Fonts::new();
    let face = Face::from_name("SourceSansPro");
    let glyphs = |fonts: &mut Fonts, features: &str| -> Vec<_> {
        let request = Request {
            features,
            ..Request::new("a0", &face, 40.0)
        };
        let layout = layout(fonts, &request);
        layout.glyphs.iter().map(|glyph| glyph.key).collect()
    };
    let plain = glyphs(&mut fonts, "");
    let zero = glyphs(&mut fonts, "zero");
    assert_eq!(plain[0], zero[0]);
    assert_ne!(plain[1], zero[1]);
    assert_ne!(fonts.raster(&plain[1]), fonts.raster(&zero[1]));
    assert_eq!(glyphs(&mut fonts, "zero,nonsense"), plain);
    assert_eq!(glyphs(&mut fonts, ""), plain);
}
