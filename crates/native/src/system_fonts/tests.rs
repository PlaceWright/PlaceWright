//! The system's own fonts, where this machine has them: a machine that lacks one says so
//! and passes, as the fonts are not ours to bring.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use placewright_text::{Face, FontWish, Fonts, Request, TextLayout};

use super::finder;

/// A few words of each script a plain Windows and a plain Android both have a font for.
const SAMPLES: [(&str, &str); 28] = [
    ("zh-Hans", "欢迎来到这个游戏，开始吧！"),
    ("zh-Hant", "歡迎來到這個遊戲，開始吧！"),
    ("ja", "こんにちは、世界のみなさん。ゲームへようこそ！"),
    ("ko", "안녕하세요, 게임에 오신 것을 환영합니다!"),
    ("ar", "مرحبًا بكم في اللعبة، هيا نلعب ١٢٣"),
    ("fa", "به بازی خوش آمدید، می‌خواهم گچ پژ"),
    ("ur", "کھیل میں خوش آمدید، ٹھیک ہے ڑے"),
    ("he", "ברוכים הבאים למשחק, שָׁלוֹם"),
    ("th", "ยินดีต้อนรับสู่เกมนี้ ที่นี่ น้ำผึ้ง"),
    ("lo", "ຍິນດີຕ້ອນຮັບສູ່ເກມນີ້"),
    ("km", "សូមស្វាគមន៍មកកាន់ល្បែងនេះ ក្រុម"),
    ("my", "ဂိမ်းမှ ကြိုဆိုပါသည် မြန်မာ"),
    ("hi", "खेल में आपका स्वागत है, क्षत्रिय ज्ञान श्री"),
    ("bn", "খেলায় স্বাগতম, ক্ষমা বন্ধু"),
    ("ta", "விளையாட்டிற்கு வரவேற்கிறோம், கொண்டு"),
    ("te", "ఆటకు స్వాగతం, క్షమించండి స్త్రీ"),
    ("kn", "ಆಟಕ್ಕೆ ಸ್ವಾಗತ, ಕ್ಷಮಿಸಿ"),
    ("ml", "ഗെയിമിലേക്ക് സ്വാഗതം, ക്ഷമിക്കൂ"),
    ("gu", "રમતમાં સ્વાગત છે, ક્ષમા જ્ઞાન"),
    ("pa", "ਖੇਡ ਵਿੱਚ ਜੀ ਆਇਆਂ ਨੂੰ, ਪ੍ਰੇਮ"),
    ("or", "ଖେଳକୁ ସ୍ୱାଗତ, କ୍ଷମା"),
    ("si", "ක්‍රීඩාවට සාදරයෙන් පිළිගනිමු, ශ්‍රී"),
    ("bo", "བོད་སྐད་ཡིག། རྒྱལ་པོ་བསྒྲུབས།"),
    ("ka", "კეთილი იყოს თქვენი მობრძანება"),
    ("hy", "Բարի գալուստ խաղ"),
    ("am", "ወደ ጨዋታው እንኳን ደህና መጡ"),
    ("vi", "Chào mừng bạn đến với trò chơi, Ưu điểm"),
    ("ru", "Добро пожаловать, ґ є ї ў ђ љ"),
];

fn supply(fonts: &mut Fonts) {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    for id in fonts.take_wanted() {
        let name = id.strip_prefix("placewright://fonts/").unwrap();
        let bytes = std::fs::read(folder.join(name)).unwrap();
        fonts.supply(&id, Rc::from(bytes)).unwrap();
    }
}

/// Lays out, and again as fonts come, until none is on its way.
fn settled(fonts: &mut Fonts, request: &Request) -> TextLayout {
    let until = Instant::now() + Duration::from_secs(60);
    let mut early = 0;
    loop {
        supply(fonts);
        let layout = fonts.layout(request);
        let glyphs = layout.glyphs.iter();
        let boxes = glyphs.filter(|glyph| glyph.key.is_missing()).count();
        if !layout.pending {
            // A character may be known to have no font while another's is on its way. Its
            // box stays: one that goes stood for a character whose font was yet to come.
            assert!(early <= boxes, "a box is never shown early");
            return layout;
        }
        early = early.max(boxes);
        assert!(Instant::now() < until, "no font came for {}", request.text);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn every_script_is_drawn_with_fonts_this_system_has() {
    let mut fonts = Fonts::new();
    fonts.find_system_fonts_with(finder());
    let mut skipped = Vec::new();
    for bold in [false, true] {
        let mut face = Face::from_name("GothamSSm");
        if bold {
            face.weight = 700;
        }
        let plain = settled(&mut fonts, &Request::new("Ag", &face, 40.0));
        for (language, text) in SAMPLES {
            fonts.set_language(language);
            let layout = settled(&mut fonts, &Request::new(text, &face, 40.0));
            if layout.glyphs.iter().any(|glyph| glyph.key.is_missing()) {
                skipped.push(language);
                continue;
            }
            let drawn = |glyph: &placewright_text::PlacedGlyph| fonts.raster(&glyph.key).height;
            assert!(
                layout.glyphs.iter().map(drawn).max() > Some(8),
                "{language}"
            );
            assert_eq!(layout.size[1], plain.size[1], "{language}");
            assert_eq!(layout.glyphs[0].y, plain.glyphs[0].y, "{language}");
        }
    }
    skipped.dedup();
    if !skipped.is_empty() {
        eprintln!("skipped: this system has no font for {skipped:?}");
    }
    // Windows comes with one for each. Its server editions, which the build machines run,
    // may be without some.
    if cfg!(windows) && std::env::var_os("CI").is_none() {
        assert!(skipped.is_empty(), "{skipped:?}");
    }
}

#[test]
fn han_characters_are_drawn_in_the_font_of_their_language() {
    let mut finder = finder();
    let languages = ["zh-Hans", "zh-Hant", "ja", "ko"];
    for language in languages {
        finder.look_for(FontWish {
            text: "直".to_owned(),
            language: language.to_owned(),
            weight: 400,
            italic: false,
        });
    }
    let until = Instant::now() + Duration::from_secs(60);
    let mut names = Vec::new();
    while names.len() < languages.len() {
        assert!(Instant::now() < until, "the finder does not answer");
        for (wish, font) in finder.found() {
            names.push((wish.language, font.map(|font| font.name)));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    eprintln!("{names:?}");
    if names.iter().any(|(_, name)| name.is_none()) {
        eprintln!("skipped: this system has no font for Chinese characters");
        return;
    }
    if cfg!(windows) && std::env::var_os("CI").is_none() {
        let mut different: Vec<_> = names.iter().map(|(_, name)| name).collect();
        different.sort();
        different.dedup();
        assert_eq!(different.len(), 4, "{names:?}");
    }
}
