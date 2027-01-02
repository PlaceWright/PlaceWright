//! Words in the scripts no font of ours has, drawn by the browser with the fonts of the
//! player's own system. A page cannot read those fonts, so the browser draws the words on a
//! canvas that is never shown, and they are taken from there. Nothing is downloaded for it.

use js_sys::{Array, Function, Object, Reflect};
use placewright_text::{DrawText, GlyphImage, Look, StrokeJoin};
use wasm_bindgen::prelude::*;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, TextMetrics};

/// How large letters are measured: large enough that no rounding shows.
const MEASURED: f32 = 200.0;
/// The longest side of a picture.
const LARGEST: f64 = 4096.0;

struct Canvas {
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    /// Tells the words of a text apart. None in a browser that cannot.
    segmenter: Option<JsValue>,
}

/// What draws such words, or none where the page cannot read back what it draws: a browser
/// set to hide what it runs on gives noise in its place.
pub fn drawn() -> Option<Box<dyn DrawText>> {
    let canvas: HtmlCanvasElement = web_sys::window()?
        .document()?
        .create_element("canvas")
        .ok()?
        .unchecked_into();
    let options = Object::new();
    set(&options, "willReadFrequently", &JsValue::TRUE);
    let context = canvas
        .get_context_with_context_options("2d", &options)
        .ok()??
        .unchecked_into();
    let drawn = Canvas {
        canvas,
        context,
        segmenter: segmenter(),
    };
    let empty = drawn.context.get_image_data(0.0, 0.0, 16.0, 16.0).ok()?;
    let clear = empty.data().iter().all(|part| *part == 0);
    clear.then(|| Box::new(drawn) as Box<dyn DrawText>)
}

fn set(on: &JsValue, name: &str, value: &JsValue) {
    let _ = Reflect::set(on, &name.into(), value);
}

fn get(of: &JsValue, name: &str) -> Option<JsValue> {
    let value = Reflect::get(of, &name.into()).ok()?;
    (!value.is_undefined()).then_some(value)
}

/// An `Intl.Segmenter` by the word.
fn segmenter() -> Option<JsValue> {
    let class: Function = get(&get(&js_sys::global(), "Intl")?, "Segmenter")?
        .dyn_into()
        .ok()?;
    let options = Object::new();
    set(&options, "granularity", &"word".into());
    Reflect::construct(&class, &Array::of2(&JsValue::UNDEFINED, &options)).ok()
}

/// The fonts a language is best drawn with, as Windows, Apple's systems, and Android and
/// Linux name theirs. Each draws the characters Chinese, Japanese and Korean share as its
/// own language has them. For the rest the browser chooses well.
fn families(language: &str) -> &'static str {
    match language {
        "ja" => {
            r#""Yu Gothic UI", "Hiragino Sans", "Noto Sans CJK JP", "Noto Sans JP", sans-serif"#
        }
        "ko" => {
            r#""Malgun Gothic", "Apple SD Gothic Neo", "Noto Sans CJK KR", "Noto Sans KR", sans-serif"#
        }
        "zh-Hans" => {
            r#""Microsoft YaHei", "PingFang SC", "Noto Sans CJK SC", "Noto Sans SC", sans-serif"#
        }
        "zh-Hant" => {
            r#""Microsoft JhengHei", "PingFang TC", "Noto Sans CJK TC", "Noto Sans TC", sans-serif"#
        }
        _ => "sans-serif",
    }
}

impl Canvas {
    fn style(&self, look: &Look, em: f32) {
        let style = if look.italic { "italic" } else { "normal" };
        let families = families(look.language);
        let context = &self.context;
        // Newer than the other properties: a browser that has it chooses by it.
        set(context, "lang", &look.language.into());
        context.set_font(&format!("{style} {} {em}px {families}", look.weight));
        let direction = if look.right_to_left { "rtl" } else { "ltr" };
        set(context, "direction", &direction.into());
        context.set_text_align("left");
    }

    fn measured(&self, text: &str) -> Option<TextMetrics> {
        self.context.measure_text(text).ok()
    }
}

impl DrawText for Canvas {
    fn measure(&mut self, text: &str, ends: &[usize], look: &Look) -> Vec<f32> {
        self.style(look, MEASURED);
        let width = |end: &usize| {
            let text = text.get(..*end)?;
            Some(self.measured(text)?.width() as f32 / MEASURED)
        };
        ends.iter().map(|end| width(end).unwrap_or(0.0)).collect()
    }

    fn draw(
        &mut self,
        text: &str,
        look: &Look,
        em: f32,
        x: f32,
        (stroke, join): (f32, StrokeJoin),
    ) -> GlyphImage {
        self.picture(text, look, em, x, stroke, join)
            .unwrap_or_default()
    }

    fn words(&mut self, text: &str) -> Option<Vec<usize>> {
        let segmenter = self.segmenter.as_ref()?;
        let segment: Function = get(segmenter, "segment")?.dyn_into().ok()?;
        let words = segment.call1(segmenter, &text.into()).ok()?;
        // A page counts characters by their halves in UTF-16, and here bytes are counted.
        let mut bytes = Vec::new();
        for (at, character) in text.char_indices() {
            bytes.extend(std::iter::repeat_n(at, character.len_utf16()));
        }
        let starts = js_sys::try_iter(&words).ok()??.filter_map(|word| {
            let at = get(&word.ok()?, "index")?.as_f64()?;
            bytes.get(at as usize).copied()
        });
        Some(starts.collect())
    }
}

impl Canvas {
    fn picture(
        &self,
        text: &str,
        look: &Look,
        em: f32,
        x: f32,
        stroke: f32,
        join: StrokeJoin,
    ) -> Option<GlyphImage> {
        self.style(look, em);
        let metrics = self.measured(text)?;
        let x = f64::from(x);
        // A mitred corner reaches further than the stroke is wide.
        let reach = match join {
            StrokeJoin::Mitre => f64::from(stroke) * 4.0,
            _ => f64::from(stroke),
        } + 1.0;
        let left = (x - metrics.actual_bounding_box_left() - reach).floor();
        let right = (x + metrics.actual_bounding_box_right() + reach).ceil();
        let top = (-metrics.actual_bounding_box_ascent() - reach).floor();
        let bottom = (metrics.actual_bounding_box_descent() + reach).ceil();
        let (width, height) = (right - left, bottom - top);
        if !(width >= 1.0 && height >= 1.0 && width <= LARGEST && height <= LARGEST) {
            return None;
        }
        let (width, height) = (width as u32, height as u32);
        if self.canvas.width() < width || self.canvas.height() < height {
            // A canvas given a size forgets how it was to write.
            self.canvas
                .set_width(self.canvas.width().max(width.next_power_of_two()));
            self.canvas
                .set_height(self.canvas.height().max(height.next_power_of_two()));
            self.style(look, em);
        }
        let (across, down) = (f64::from(width), f64::from(height));
        self.context.clear_rect(0.0, 0.0, across, down);
        self.context.fill_text(text, x - left, -top).ok()?;
        if stroke > 0.0 {
            self.context.set_line_width(f64::from(stroke) * 2.0);
            self.context.set_line_join(match join {
                StrokeJoin::Round => "round",
                StrokeJoin::Bevel => "bevel",
                StrokeJoin::Mitre => "miter",
            });
            self.context.stroke_text(text, x - left, -top).ok()?;
        }
        let drawn = self.context.get_image_data(0.0, 0.0, across, down).ok()?;
        let coverage = drawn.data().iter().skip(3).step_by(4).copied().collect();
        Some(GlyphImage {
            left: left as i32,
            top: top as i32,
            width,
            height,
            coverage,
        })
    }
}
