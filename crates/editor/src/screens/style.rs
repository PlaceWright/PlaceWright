//! What `egui` draws with: our letters, the room round things, and the theme's colours in
//! every place `egui` has a colour of its own.

use egui::epaint::text::VariationCoords;
use egui::style::{Selection, WidgetVisuals, Widgets};
use egui::{
    vec2, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Margin, Shadow,
    Stroke, TextStyle, Visuals,
};

use crate::theme::{Base, Theme, Use};

/// The family of the heavier letters. `egui` has no weights: its `strong` is a colour.
const SEMIBOLD: &str = "semibold";

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// Gives a context what stays the same whatever the theme: the letters, which are the
/// wizard's, and the spacing.
pub fn set_up(ctx: &egui::Context) {
    let wix: &[u8] = include_bytes!("../../../../assets/fonts/WixMadeforText.ttf");
    let mono: &[u8] = include_bytes!("../../../../assets/fonts/RobotoMono.ttf");
    let mut all = FontDefinitions::default();
    let rest = all.families[&FontFamily::Proportional].clone();
    for (name, bytes, weight, family) in [
        ("wix-400", wix, 400.0, FontFamily::Proportional),
        ("wix-600", wix, 600.0, FontFamily::Name(SEMIBOLD.into())),
        ("mono-400", mono, 400.0, FontFamily::Monospace),
    ] {
        let tweak = FontTweak {
            coords: VariationCoords::new([(b"wght", weight)]),
            ..FontTweak::default()
        };
        let data = FontData::from_static(bytes).tweak(tweak);
        all.font_data.insert(name.to_owned(), data.into());
        let mut chain = vec![name.to_owned()];
        chain.extend(rest.iter().cloned());
        all.families.insert(family, chain);
    }
    ctx.set_fonts(all);
    ctx.all_styles_mut(|style| {
        for (kind, font) in [
            (TextStyle::Body, FontId::proportional(13.0)),
            (TextStyle::Button, FontId::proportional(13.0)),
            (TextStyle::Small, FontId::proportional(11.5)),
            (TextStyle::Heading, semibold(20.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ] {
            style.text_styles.insert(kind, font);
        }
        let spacing = &mut style.spacing;
        spacing.item_spacing = vec2(6.0, 4.0);
        spacing.button_padding = vec2(8.0, 3.0);
        spacing.menu_margin = Margin::same(5);
        spacing.interact_size.y = 20.0;
        // A debug build marks in orange each box whose edge is between pixels.
        #[cfg(debug_assertions)]
        {
            style.debug.show_unaligned = false;
        }
    });
}

/// Gives a context a theme's colours.
pub fn apply(ctx: &egui::Context, theme: &Theme) {
    let visuals = visuals(theme);
    // `egui` keeps a style for light and one for dark, and the theme is the one for both.
    for of in [egui::Theme::Light, egui::Theme::Dark] {
        ctx.set_visuals_of(of, visuals.clone());
    }
}

fn visuals(theme: &Theme) -> Visuals {
    let of = |of: Use| theme.get(of);
    let line = |colour: Use| Stroke::new(1.0, of(colour));
    let none = Stroke::NONE;
    let round = CornerRadius::same(4);
    let widget = |fill: Use, edge: Stroke, text: Use| WidgetVisuals {
        bg_fill: of(fill),
        weak_bg_fill: of(fill),
        bg_stroke: edge,
        fg_stroke: line(text),
        corner_radius: round,
        expansion: 0.0,
    };
    let shadow = |blur: u8| Shadow {
        offset: [0, 3],
        blur,
        spread: 0,
        color: of(Use::Shadow),
    };
    let mut all = match theme.base() {
        Base::Light => Visuals::light(),
        Base::Dark => Visuals::dark(),
    };
    all.override_text_color = None;
    all.weak_text_color = Some(of(Use::TextFaint));
    all.widgets = Widgets {
        noninteractive: widget(Use::Panel, line(Use::Edge), Use::Text),
        inactive: widget(Use::Button, none, Use::Text),
        hovered: widget(Use::ButtonHovered, line(Use::Edge), Use::TextStrong),
        active: widget(Use::ButtonPressed, line(Use::Accent), Use::TextStrong),
        open: widget(Use::ButtonPressed, line(Use::Edge), Use::TextStrong),
    };
    all.selection = Selection {
        bg_fill: of(Use::Selection),
        stroke: line(Use::TextOnSelection),
    };
    all.hyperlink_color = of(Use::Link);
    all.faint_bg_color = of(Use::Stripe);
    all.extreme_bg_color = of(Use::Field);
    all.text_edit_bg_color = Some(of(Use::Field));
    all.code.bg_color = of(Use::Field);
    all.code.stroke = none;
    all.code.text_color = Some(of(Use::Text));
    all.ime_composition.active_underline_stroke = Stroke::new(2.0, of(Use::Text));
    all.ime_composition.inactive_underline_stroke = line(Use::TextFaint);
    all.warn_fg_color = of(Use::Warning);
    all.error_fg_color = of(Use::Error);
    all.window_fill = of(Use::Popup);
    all.window_stroke = line(Use::Edge);
    all.window_shadow = shadow(18);
    all.popup_shadow = shadow(10);
    all.menu_corner_radius = CornerRadius::same(6);
    all.panel_fill = of(Use::Panel);
    all.text_cursor.stroke = Stroke::new(1.5, of(Use::TextStrong));
    all.grid.stripe_fill = Some(of(Use::Stripe));
    all.table.stripe_fill = Some(of(Use::Stripe));
    all.table.header_fill = of(Use::Bar);
    all.table.hovered_row_fill = Some(of(Use::Hovered));
    all.table.selected_row_fill = Some(of(Use::Selection));
    all.table.resize_stroke = Some(line(Use::Edge));
    all
}
