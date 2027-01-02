//! How the panel looks, dark and light. The colours are the editor's own two themes'.

use egui::{Color32, CornerRadius, Stroke, Visuals};

#[derive(Clone, Copy)]
pub struct Style {
    pub dark: bool,
    pub panel: Color32,
    pub bar: Color32,
    pub field: Color32,
    pub stripe: Color32,
    pub edge: Color32,
    pub text: Color32,
    pub strong: Color32,
    pub faint: Color32,
    pub link: Color32,
    pub button: Color32,
    pub hovered: Color32,
    pub pressed: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub selection: Color32,
    pub on_selection: Color32,
    pub changed: Color32,
    /// Behind what differs.
    pub differs: Color32,
    pub error: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const DARK: Style = Style {
    dark: true,
    panel: rgb(0x22272e),
    bar: rgb(0x1d2127),
    field: rgb(0x171a1f),
    stripe: rgb(0x262b33),
    edge: rgb(0x3a424d),
    text: rgb(0xd5dae2),
    strong: rgb(0xffffff),
    faint: rgb(0x97a1b0),
    link: rgb(0x7fb0ff),
    button: rgb(0x323943),
    hovered: rgb(0x3f4854),
    pressed: rgb(0x4c5766),
    accent: rgb(0x3a78f2),
    on_accent: rgb(0xffffff),
    selection: rgb(0x27508f),
    on_selection: rgb(0xffffff),
    changed: rgb(0xf2b75c),
    differs: rgb(0x43381f),
    error: rgb(0xff8a80),
};

const LIGHT: Style = Style {
    dark: false,
    panel: rgb(0xf7f8fa),
    bar: rgb(0xeceff4),
    field: rgb(0xffffff),
    stripe: rgb(0xeff1f5),
    edge: rgb(0xcbd1db),
    text: rgb(0x252c38),
    strong: rgb(0x0c111b),
    faint: rgb(0x596375),
    link: rgb(0x0b4fd6),
    button: rgb(0xe6eaf1),
    hovered: rgb(0xd6deeb),
    pressed: rgb(0xc2cee2),
    accent: rgb(0x1257e0),
    on_accent: rgb(0xffffff),
    selection: rgb(0xcbdcfb),
    on_selection: rgb(0x0b1a3a),
    changed: rgb(0x8a5300),
    differs: rgb(0xfdeecb),
    error: rgb(0xb3261e),
};

impl Style {
    pub fn of(dark: bool) -> Style {
        if dark {
            DARK
        } else {
            LIGHT
        }
    }

    /// Has what is drawn in `ui` look so.
    pub fn lay_on(&self, ui: &mut egui::Ui) {
        let mut visuals = match self.dark {
            true => Visuals::dark(),
            false => Visuals::light(),
        };
        visuals.override_text_color = Some(self.text);
        visuals.panel_fill = self.panel;
        visuals.extreme_bg_color = self.field;
        visuals.text_edit_bg_color = Some(self.field);
        visuals.faint_bg_color = self.stripe;
        visuals.selection.bg_fill = self.selection;
        visuals.selection.stroke = Stroke::new(1.0, self.accent);
        let widgets = &mut visuals.widgets;
        for (widget, fill) in [
            (&mut widgets.noninteractive, self.panel),
            (&mut widgets.inactive, self.button),
            (&mut widgets.hovered, self.hovered),
            (&mut widgets.active, self.pressed),
            (&mut widgets.open, self.hovered),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::new(1.0, self.edge);
            widget.fg_stroke = Stroke::new(1.0, self.text);
            widget.corner_radius = CornerRadius::same(4);
            widget.expansion = 0.0;
        }
        *ui.visuals_mut() = visuals;
        let spacing = ui.spacing_mut();
        spacing.item_spacing = egui::vec2(6.0, 4.0);
        spacing.button_padding = egui::vec2(8.0, 3.0);
        spacing.interact_size.y = 22.0;
    }
}
