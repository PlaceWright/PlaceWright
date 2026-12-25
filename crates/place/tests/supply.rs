//! Files of every type an asset may be, made into what a pack holds.

use std::borrow::Cow;
use std::io::Cursor;
use std::rc::Rc;

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use placewright_pack::{image as packed, FileType, Kind};
use placewright_place::{family_faces, supply, ModelFile, StandsFor};
use placewright_testkit::animations::RAISE;
use placewright_testkit::files;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255; 4];

fn pixels(file: &[u8]) -> Vec<[u8; 4]> {
    let (kind, made) = supply(file).unwrap();
    assert_eq!((kind, FileType::of(&made)), (Kind::Image, FileType::Png));
    let image = packed::decode(&made).unwrap();
    assert_eq!((image.width, image.height), (2, 2));
    let pixels = image.rgba.chunks(4).map(|p| p.try_into().unwrap());
    pixels.collect()
}

/// The four pixels as a file of a type.
fn written(format: ImageFormat, of: [[u8; 4]; 4]) -> Vec<u8> {
    let image = RgbaImage::from_fn(2, 2, |x, y| Rgba(of[(y * 2 + x) as usize]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::from(image)
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

#[test]
fn an_image_of_every_type_is_packed_as_one_the_client_reads() {
    let all = [RED, GREEN, BLUE, WHITE];
    assert_eq!(pixels(&files::bmp()), all);
    assert_eq!(
        pixels(&files::tga()),
        [RED, GREEN, BLUE, [255, 255, 255, 128]]
    );
    let clear = [RED, GREEN, BLUE, [0; 4]];
    for (format, file_type) in [
        (ImageFormat::Gif, FileType::Gif),
        (ImageFormat::WebP, FileType::Webp),
        (ImageFormat::Tga, FileType::Tga),
    ] {
        let file = written(format, clear);
        assert_eq!(FileType::of(&file), file_type);
        assert_eq!(pixels(&file), clear, "{file_type}");
    }
    // One the client reads already is not touched.
    let png = packed::encode_png(2, 2, &all.concat()).unwrap();
    assert!(matches!(supply(&png), Ok((Kind::Image, Cow::Borrowed(same))) if same == png));
}

#[test]
fn a_damaged_or_too_large_image_is_refused() {
    let gif = written(ImageFormat::Gif, [RED; 4]);
    let webp = written(ImageFormat::WebP, [RED; 4]);
    for cut in [&gif[..12], &webp[..20], &files::bmp()[..30]] {
        assert!(supply(cut).is_err(), "{cut:?}");
    }
    let mut large = files::tga();
    // Packed colour, and 65535 by 65535 of it.
    large[2] = 10;
    large[12..16].fill(0xff);
    assert_eq!(FileType::of(&large), FileType::Tga);
    assert!(supply(&large).is_err());
}

#[test]
fn a_flac_sound_is_packed_as_the_same_samples() {
    let quiet = [0; 12];
    for (bits, loud, half) in [
        (8, 127, -64),
        (16, 32767, -16384),
        (24, 8_388_607, -4_194_304),
    ] {
        let mut samples = vec![loud, half, 0, 1];
        samples.extend(quiet);
        let file = files::flac(&samples, bits);
        let (kind, wav) = supply(&file).unwrap();
        assert_eq!((kind, FileType::of(&wav)), (Kind::Sound, FileType::Wav));
        let clip = placewright_sound::read(&wav).unwrap();
        assert_eq!((clip.rate, clip.channels, clip.frames()), (8000, 1, 16));
        assert!(clip.samples[0] > 0.99 && clip.samples[1] == -0.5, "{bits}");
        assert_eq!(clip.samples[2], 0.0);
        assert!(clip.samples[3] > 0.0);
        // A tag before it is passed over, and one cut short is refused.
        let tagged = [b"ID3\x04\0\0\0\0\0\x02..", &file[..]].concat();
        assert_eq!(supply(&tagged).unwrap().1, wav);
        assert!(supply(&file[..file.len() - 9]).is_err());
    }
}

#[test]
fn a_font_family_lists_its_faces() {
    let file = br#"{"name":"Ours","faces":[
        {"name":"Regular","weight":400,"style":"normal","assetId":"rbxassetid://11"},
        {"name":"Bold Italic","weight":700,"style":"italic","assetId":"rbxassetid://12"},
        {"name":"Lost","weight":900}]}"#;
    let faces = family_faces(file).unwrap();
    assert_eq!(faces.len(), 2);
    assert_eq!((faces[1].weight, faces[1].italic), (700, true));
    let (kind, lines) = supply(file).unwrap();
    assert_eq!(kind, Kind::Font);
    assert_eq!(
        std::str::from_utf8(&lines).unwrap(),
        "placewright-font-family 1\nface 400 normal rbxassetid://11\nface 700 italic \
         rbxassetid://12\n"
    );
    let empty = br#"{"faces":[{"weight":1}],"x":"\"assetId\""}"#;
    assert!(family_faces(empty).is_err());
}

#[test]
fn a_model_file_says_what_it_is_and_what_it_stands_for() {
    let classes = Rc::new(placewright_classdata::class_db());
    let open = |text: &str| ModelFile::open(text.as_bytes(), &classes).unwrap();
    let of = |class: &str, property: &str| {
        open(&format!(
            r#"<roblox version="4"><Item class="{class}" referent="A"><Properties>
            <Content name="{property}"><url>rbxassetid://5</url></Content></Properties></Item></roblox>"#
        ))
    };
    let image = Some(StandsFor::Image("rbxassetid://5".into()));
    for (class, property) in [
        ("Decal", "Texture"),
        ("Shirt", "ShirtTemplate"),
        ("Pants", "PantsTemplate"),
        ("ShirtGraphic", "Graphic"),
    ] {
        let file = of(class, property);
        assert_eq!(file.stands_for(true), image, "{class}");
        assert_eq!(file.stands_for(false), None);
        assert!(!file.has_animation());
    }
    let clip = of("Animation", "AnimationId").stands_for(false);
    assert_eq!(clip, Some(StandsFor::Animation("rbxassetid://5".into())));
    assert!(open(RAISE).is_animation());
    // One that lies in a model does not make the model an animation.
    let inside = RAISE
        .replace(
            "<roblox version=\"4\">",
            "<roblox version=\"4\"><Item class=\"Folder\" referent=\"Z\">",
        )
        .replace("</roblox>", "</Item></roblox>");
    let inside = open(&inside);
    assert!(inside.has_animation() && !inside.is_animation());
    assert!(ModelFile::open(b"<roblox!", &classes).is_err());
}
