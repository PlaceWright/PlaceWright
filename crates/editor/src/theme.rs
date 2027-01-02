//! A theme: what each colour of the editor is, by its use. Themes are TOML files, the
//! editor's own light and dark among them, and no colour is named anywhere else.

use std::ops::Range;
use std::sync::OnceLock;

use egui::Color32;
use toml_edit::{Document, Item};

/// Declares the uses a colour has, with their names in a theme's file.
macro_rules! uses {
    ($($(#[$doc:meta])* $use:ident = $name:literal,)*) => {
        /// What a colour is for.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Use { $($(#[$doc])* $use,)* }

        impl Use {
            /// Every use, in the order a theme's file has them.
            pub const ALL: &'static [Use] = &[$(Use::$use,)*];

            /// Its name in a theme's file.
            pub fn name(self) -> &'static str {
                match self { $(Use::$use => $name,)* }
            }
        }
    };
}

uses! {
    /// What is behind everything, and where there is no place open.
    Window = "window",
    /// The bar on top.
    Bar = "bar",
    Panel = "panel",
    /// Where something is typed or listed.
    Field = "field",
    /// Menus and what shows over the rest.
    Popup = "popup",
    /// Every other row of a list.
    Stripe = "stripe",
    Edge = "edge",
    Shadow = "shadow",
    Text = "text",
    TextStrong = "text_strong",
    /// Words that explain, quieter than the rest.
    TextFaint = "text_faint",
    Link = "link",
    Button = "button",
    ButtonHovered = "button_hovered",
    ButtonPressed = "button_pressed",
    /// What stands out: the button most wanted, and a tool in use.
    Accent = "accent",
    TextOnAccent = "text_on_accent",
    /// A row the pointer is over.
    Hovered = "hovered",
    Selection = "selection",
    TextOnSelection = "text_on_selection",
    Error = "error",
    Warning = "warning",
    Done = "done",
    Added = "added",
    Removed = "removed",
    Changed = "changed",
    IconWorld = "icon_world",
    IconContainer = "icon_container",
    IconScript = "icon_script",
    IconInterface = "icon_interface",
    IconEffect = "icon_effect",
    IconOther = "icon_other",
    /// The box round what is selected, in the view.
    MarkSelected = "mark_selected",
    /// The box round what a click would select.
    MarkHovered = "mark_hovered",
    /// The handles in the view, each with its letter.
    AxisX = "axis_x",
    AxisY = "axis_y",
    AxisZ = "axis_z",
    /// Behind words written over the world.
    MarkGround = "mark_ground",
}

/// Which words are read on which grounds, and how plain they must be there: the contrast
/// the Web Content Accessibility Guidelines ask of words, and of what need only be seen.
const READ: &[(Use, Use, f32)] = &[
    (Use::Text, Use::Window, 4.5),
    (Use::Text, Use::Bar, 4.5),
    (Use::Text, Use::Panel, 4.5),
    (Use::Text, Use::Field, 4.5),
    (Use::Text, Use::Popup, 4.5),
    (Use::Text, Use::Stripe, 4.5),
    (Use::Text, Use::Button, 4.5),
    (Use::Text, Use::Hovered, 4.5),
    (Use::TextStrong, Use::Panel, 4.5),
    (Use::TextFaint, Use::Panel, 4.5),
    (Use::TextFaint, Use::Window, 4.5),
    (Use::Link, Use::Panel, 4.5),
    (Use::TextOnAccent, Use::Accent, 4.0),
    (Use::TextOnSelection, Use::Selection, 4.5),
    (Use::Error, Use::Panel, 4.5),
    (Use::Warning, Use::Panel, 4.5),
    (Use::Done, Use::Panel, 4.5),
    (Use::IconWorld, Use::Panel, 3.0),
    (Use::IconContainer, Use::Panel, 3.0),
    (Use::IconScript, Use::Panel, 3.0),
    (Use::IconInterface, Use::Panel, 3.0),
    (Use::IconEffect, Use::Panel, 3.0),
    (Use::IconOther, Use::Panel, 3.0),
];

/// The theme that what another leaves out comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    name: String,
    base: Base,
    colours: Vec<Color32>,
}

/// Something wrong with a file of the person's, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// Counted from 1.
    pub line: Option<usize>,
    pub words: String,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(f, "line {line}: {}", self.words),
            None => f.write_str(&self.words),
        }
    }
}

/// The line of a text that a span of its bytes begins on.
pub(crate) fn line_of(text: &str, span: Option<Range<usize>>) -> Option<usize> {
    let before = text.get(..span?.start)?;
    Some(before.matches('\n').count() + 1)
}

/// A TOML file as it was read, or what stops it being read.
pub(crate) fn document(text: &str) -> Result<Document<&str>, Fault> {
    Document::parse(text).map_err(|error| Fault {
        line: line_of(text, error.span()),
        words: error.message().to_owned(),
    })
}

impl Theme {
    /// The editor's own light theme.
    pub fn light() -> &'static Theme {
        static LIGHT: OnceLock<Theme> = OnceLock::new();
        LIGHT.get_or_init(|| own(include_str!("../themes/light.toml")))
    }

    /// The editor's own dark theme.
    pub fn dark() -> &'static Theme {
        static DARK: OnceLock<Theme> = OnceLock::new();
        DARK.get_or_init(|| own(include_str!("../themes/dark.toml")))
    }

    /// A theme from its file, with a warning for each line that is not understood and for
    /// words that can hardly be read.
    pub fn read(text: &str) -> Result<(Theme, Vec<Fault>), Fault> {
        let written = Written::read(text)?;
        let base = match written.base {
            Base::Light => Theme::light(),
            Base::Dark => Theme::dark(),
        };
        let mut theme = Theme {
            name: written.name,
            base: written.base,
            colours: base.colours.clone(),
        };
        for (at, colour, _) in &written.colours {
            theme.colours[*at as usize] = *colour;
        }
        let line = |of: Use| {
            let set = written.colours.iter().find(|(at, ..)| *at == of);
            set.and_then(|(.., line)| *line)
        };
        let mut warnings = written.warnings;
        for &(words, ground, least) in READ {
            // What is the base's alone is not this theme's fault.
            let Some(line) = line(words).or_else(|| line(ground)) else {
                continue;
            };
            let has = contrast(theme.get(words), theme.get(ground));
            if has < least {
                warnings.push(Fault {
                    line: Some(line),
                    words: format!(
                        "`{}` is hard to read on `{}`: their contrast is {has:.1} to 1, and \
                         {least} or more is wanted",
                        words.name(),
                        ground.name()
                    ),
                });
            }
        }
        Ok((theme, warnings))
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn base(&self) -> Base {
        self.base
    }

    /// The colour of a use.
    pub fn get(&self, of: Use) -> Color32 {
        self.colours[of as usize]
    }
}

/// One of the editor's own themes, which has every colour.
fn own(text: &str) -> Theme {
    let written = Written::read(text).unwrap_or_else(|fault| panic!("a theme of ours: {fault}"));
    let colour = |of: Use| {
        let set = written.colours.iter().find(|(at, ..)| *at == of);
        let missing = || panic!("a theme of ours has no `{}`", of.name());
        set.map_or_else(missing, |(_, colour, _)| *colour)
    };
    Theme {
        colours: Use::ALL.iter().map(|of| colour(*of)).collect(),
        name: written.name,
        base: written.base,
    }
}

/// What a theme's file says.
struct Written {
    name: String,
    base: Base,
    colours: Vec<(Use, Color32, Option<usize>)>,
    warnings: Vec<Fault>,
}

impl Written {
    fn read(text: &str) -> Result<Written, Fault> {
        let document = document(text)?;
        let fault = |item: Option<&Item>, words: String| Fault {
            line: item.and_then(|item| line_of(text, item.span())),
            words,
        };
        let table = document.as_table();
        let word = |name: &str| {
            let item = table.get(name);
            let missing = || fault(None, format!("`{name}` is missing"));
            let item = item.ok_or_else(missing)?;
            let wrong = || fault(Some(item), format!("`{name}` is to be words in quotes"));
            item.as_str().map(|word| (word, item)).ok_or_else(wrong)
        };
        let (name, item) = word("name")?;
        if name.trim().is_empty() {
            return Err(fault(Some(item), "`name` is empty".to_owned()));
        }
        let (base, item) = word("base")?;
        let base = match base {
            "light" => Base::Light,
            "dark" => Base::Dark,
            other => {
                let words = format!("`base` is `{other}`, and is to be `light` or `dark`");
                return Err(fault(Some(item), words));
            }
        };
        let mut warnings = Vec::new();
        let unknown = |key: &str, table: &toml_edit::Table, what: &str| Fault {
            line: line_of(text, table.key(key).and_then(|key| key.span())),
            words: format!("there is no {what} `{key}`"),
        };
        for (key, _) in table {
            if !["name", "base", "colours"].contains(&key) {
                warnings.push(unknown(key, table, "setting"));
            }
        }
        let mut colours = Vec::new();
        if let Some(item) = table.get("colours") {
            let named = item.as_table().ok_or_else(|| {
                let words = "`colours` is to be a table: a line `[colours]`, then a colour on each";
                fault(Some(item), words.to_owned())
            })?;
            for (key, item) in named {
                let Some(of) = Use::ALL.iter().find(|of| of.name() == key) else {
                    warnings.push(unknown(key, named, "colour"));
                    continue;
                };
                let colour = item.as_str().and_then(hex).ok_or_else(|| {
                    let words = format!("`{key}` is to be a colour, such as \"#3a78f2\"");
                    fault(Some(item), words)
                })?;
                colours.push((*of, colour, line_of(text, item.span())));
            }
        }
        Ok(Written {
            name: name.trim().to_owned(),
            base,
            colours,
            warnings,
        })
    }
}

/// A colour as `#rrggbb`, or `#rrggbbaa` for one that is seen through.
fn hex(text: &str) -> Option<Color32> {
    let digits = text.strip_prefix('#')?;
    if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let all = u32::from_str_radix(digits, 16).ok()?;
    let [a, b, c, d] = all.to_be_bytes();
    match digits.len() {
        6 => Some(Color32::from_rgb(b, c, d)),
        8 => Some(Color32::from_rgba_unmultiplied(a, b, c, d)),
        _ => None,
    }
}

/// How much two colours stand out from each other, from 1 for not at all to 21 for black on
/// white, as the Web Content Accessibility Guidelines reckon it.
fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |colour: Color32| {
        let [r, g, b, _] = egui::Rgba::from(colour).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_themes_can_be_read_and_have_every_colour() {
        for (theme, text, base) in [
            (
                Theme::light(),
                include_str!("../themes/light.toml"),
                Base::Light,
            ),
            (
                Theme::dark(),
                include_str!("../themes/dark.toml"),
                Base::Dark,
            ),
        ] {
            assert_eq!(theme.base(), base);
            let (again, warnings) = Theme::read(text).unwrap();
            assert_eq!(warnings, []);
            assert_eq!(&again, theme);
        }
    }

    #[test]
    fn a_theme_of_one_changed_colour_is_its_base_but_for_that() {
        let text = "name = \"Mine\"\nbase = \"dark\"\n[colours]\npanel = \"#203040\"\n";
        let (theme, warnings) = Theme::read(text).unwrap();
        assert_eq!((theme.name(), warnings.len()), ("Mine", 0));
        for &of in Use::ALL {
            let wanted = match of {
                Use::Panel => hex("#203040").unwrap(),
                _ => Theme::dark().get(of),
            };
            assert_eq!(theme.get(of), wanted, "{}", of.name());
        }
    }

    #[test]
    fn what_is_wrong_is_named_with_its_line() {
        let fault = |text: &str| Theme::read(text).unwrap_err().to_string();
        assert_eq!(fault("base = \"dark\"\n"), "`name` is missing");
        let wrong = fault("name = \"A\"\n\nbase = \"blue\"\n");
        assert_eq!(
            wrong,
            "line 3: `base` is `blue`, and is to be `light` or `dark`"
        );
        let wrong = fault("name = \"A\"\nbase = \"dark\"\n[colours]\ntext = \"#12345\"\n");
        assert!(
            wrong.starts_with("line 4: `text` is to be a colour"),
            "{wrong}"
        );
        let wrong = fault("name = \"A\"\nbase = \"dark\"\n[colours]\ntext = #12\n");
        assert!(wrong.starts_with("line 4: "), "{wrong}");
    }

    #[test]
    fn what_is_odd_is_warned_of_and_not_refused() {
        let text = "name = \"A\"\nbase = \"light\"\nsize = 3\n\n[colours]\nsky = \"#ffffff\"\n\
                    text = \"#e0e0e0\"\n";
        let (theme, warnings) = Theme::read(text).unwrap();
        assert_eq!(theme.get(Use::Text), hex("#e0e0e0").unwrap());
        let said: Vec<String> = warnings.iter().map(Fault::to_string).collect();
        assert_eq!(said[0], "line 3: there is no setting `size`");
        assert_eq!(said[1], "line 6: there is no colour `sky`");
        assert!(said[2].starts_with("line 7: `text` is hard to read on `window`"));
    }
}
