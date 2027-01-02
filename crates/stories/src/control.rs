//! The controls of a story: what each may be, what it is now, and what of it is kept when the
//! story is loaded again.

use serde_json::{json, Value as Json};

/// What a control may be set to, and is.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text(String),
    Number {
        value: f64,
        min: Option<f64>,
        max: Option<f64>,
        step: Option<f64>,
        /// Whether it is set along a line from the least to the most.
        slides: bool,
    },
    Flag(bool),
    /// Red, green and blue, from 0 to 1.
    Colour([f32; 3]),
    /// A colour and how much is seen through it.
    Clear([f32; 3], f32),
    /// One of a list, by its place in it. `None` where the story's default is not in the list.
    Choice {
        options: Vec<String>,
        at: Option<usize>,
    },
    /// An instance of the game by its full name, or none if that is empty.
    Object {
        class: String,
        path: String,
    },
    Group(Vec<Control>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub name: String,
    /// What it is in the story's table, which need not be a text.
    key: Json,
    pub kind: Kind,
    /// As the story has it.
    first: Kind,
}

/// A control set to something: the keys that lead to it, and the value as the host in the
/// runtime reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub path: Vec<Json>,
    pub value: Json,
}

fn colour(value: &Json) -> [f32; 3] {
    [0, 1, 2].map(|at| value[at].as_f64().unwrap_or(1.0) as f32)
}

impl Kind {
    fn read(said: &Json) -> Option<Kind> {
        let value = &said["value"];
        let words = |of: &Json| of.as_str().unwrap_or_default().to_owned();
        Some(match said["type"].as_str()? {
            "String" => Kind::Text(words(value)),
            kind @ ("Number" | "Slider") => {
                let (min, max) = (said["min"].as_f64(), said["max"].as_f64());
                Kind::Number {
                    value: value.as_f64()?,
                    min,
                    max,
                    step: said["step"].as_f64().filter(|step| *step > 0.0),
                    slides: kind == "Slider" && min < max && min.is_some(),
                }
            }
            "Boolean" => Kind::Flag(value.as_bool()?),
            "Color3" => Kind::Colour(colour(value)),
            "RGBA" => Kind::Clear(colour(value), value[3].as_f64().unwrap_or(0.0) as f32),
            "Choose" => {
                let options = said["options"].as_array()?.iter().map(words);
                let at = value.as_u64().and_then(|at| at.checked_sub(1));
                Kind::Choice {
                    options: options.collect(),
                    at: at.map(|at| at as usize),
                }
            }
            "Object" => Kind::Object {
                class: words(&said["class"]),
                path: words(value),
            },
            "Group" => Kind::Group(read(&said["controls"])),
            _ => return None,
        })
    }

    fn told(&self) -> Json {
        match self {
            Kind::Text(text) => json!(text),
            Kind::Number { value, .. } => json!(value),
            Kind::Flag(flag) => json!(flag),
            Kind::Colour(colour) => json!(colour),
            Kind::Clear([r, g, b], clear) => json!([r, g, b, clear]),
            Kind::Choice { at, .. } => json!(at.map(|at| at + 1)),
            Kind::Object { path, .. } => json!(path),
            Kind::Group(_) => Json::Null,
        }
    }

    /// What was chosen before, if this can still be that.
    fn with(&self, before: &Kind) -> Option<Kind> {
        match (self, before) {
            (Kind::Text(_), Kind::Text(_))
            | (Kind::Flag(_), Kind::Flag(_))
            | (Kind::Colour(_), Kind::Colour(_))
            | (Kind::Clear(..), Kind::Clear(..)) => Some(before.clone()),
            (
                &Kind::Number {
                    min,
                    max,
                    step,
                    slides,
                    ..
                },
                &Kind::Number {
                    value,
                    slides: slid,
                    ..
                },
            ) => {
                let fits = min.is_none_or(|min| value >= min) && max.is_none_or(|max| value <= max);
                (fits && slides == slid).then_some(Kind::Number {
                    value,
                    min,
                    max,
                    step,
                    slides,
                })
            }
            (
                Kind::Choice { options, .. },
                Kind::Choice {
                    options: others,
                    at,
                },
            ) => {
                let label = others.get((*at)?)?;
                // Two may be called alike, as functions are: the same place is then the best
                // guess there is.
                let same = at.filter(|at| options.get(*at) == Some(label));
                let at = same.or_else(|| options.iter().position(|option| option == label))?;
                Some(Kind::Choice {
                    options: options.clone(),
                    at: Some(at),
                })
            }
            (Kind::Object { class, .. }, Kind::Object { class: other, path }) => (class == other)
                .then(|| Kind::Object {
                    class: class.clone(),
                    path: path.clone(),
                }),
            _ => None,
        }
    }

    /// What a text on a command line sets it to.
    fn parse(&self, text: &str) -> Result<Kind, String> {
        let colour = |text: &str| {
            let digits = text.strip_prefix('#').unwrap_or(text);
            let number = u32::from_str_radix(digits, 16).ok();
            let number = number.filter(|_| digits.len() == 6);
            let number = number.ok_or("a colour is written as #ff8800")?;
            Ok::<_, String>([16, 8, 0].map(|by| (number >> by & 0xff) as f32 / 255.0))
        };
        let number = |text: &str| {
            let number = text.parse().ok().filter(|number: &f64| number.is_finite());
            number.ok_or_else(|| format!("`{text}` is no number"))
        };
        Ok(match self {
            Kind::Text(_) => Kind::Text(text.to_owned()),
            &Kind::Number {
                min,
                max,
                step,
                slides,
                ..
            } => {
                let value = number(text)?;
                let less = min.filter(|min| value < *min);
                if let Some(end) = less.or(max.filter(|max| value > *max)) {
                    let side = if less.is_some() { "least" } else { "most" };
                    return Err(format!("{text} is out of its range: the {side} is {end}"));
                }
                Kind::Number {
                    value,
                    min,
                    max,
                    step,
                    slides,
                }
            }
            Kind::Flag(_) => match text {
                "true" => Kind::Flag(true),
                "false" => Kind::Flag(false),
                _ => return Err("it is `true` or `false`".to_owned()),
            },
            Kind::Colour(_) => Kind::Colour(colour(text)?),
            Kind::Clear(..) => match text.split_once('/') {
                Some((text, clear)) => {
                    Kind::Clear(colour(text)?, number(clear)?.clamp(0.0, 1.0) as f32)
                }
                None => Kind::Clear(colour(text)?, 0.0),
            },
            Kind::Choice { options, .. } => {
                let at = options.iter().position(|option| option == text);
                let at = at.ok_or_else(|| format!("it is one of: {}", options.join(", ")))?;
                Kind::Choice {
                    options: options.clone(),
                    at: Some(at),
                }
            }
            Kind::Object { class, .. } => Kind::Object {
                class: class.clone(),
                path: text.to_owned(),
            },
            Kind::Group(controls) => {
                let inside: Vec<&str> = controls.iter().map(|each| each.name.as_str()).collect();
                return Err(format!("it is a group, of: {}", inside.join(", ")));
            }
        })
    }
}

/// The controls of a story as the host in the runtime describes them.
pub fn read(said: &Json) -> Vec<Control> {
    let all = said.as_array().into_iter().flatten();
    all.filter_map(|said| {
        let kind = Kind::read(said)?;
        Some(Control {
            name: said["name"].as_str()?.to_owned(),
            key: said["key"].clone(),
            first: kind.clone(),
            kind,
        })
    })
    .collect()
}

/// Sets each control to what the one of its name was set to before, where it can still be
/// that. The others stay as the story has them, and so do those nobody had changed: a default
/// that is another now is what was just written.
pub fn keep(controls: &mut [Control], before: &[Control]) {
    for control in controls {
        let Some(old) = before.iter().find(|old| old.name == control.name) else {
            continue;
        };
        if let (Kind::Group(inner), Kind::Group(before)) = (&mut control.kind, &old.kind) {
            keep(inner, before);
        } else if old.is_changed() {
            control.kind = control.kind.with(&old.kind).unwrap_or(control.kind.clone());
        }
    }
}

/// What the controls that are not as the story has them are set to.
pub fn settings(controls: &[Control]) -> Vec<Setting> {
    let mut all = Vec::new();
    gather(controls, &mut Vec::new(), &mut all);
    all
}

fn gather(controls: &[Control], path: &mut Vec<Json>, all: &mut Vec<Setting>) {
    for control in controls {
        path.push(control.key.clone());
        match &control.kind {
            Kind::Group(inner) => gather(inner, path, all),
            kind if control.is_changed() => all.push(Setting {
                path: path.clone(),
                value: kind.told(),
            }),
            _ => {}
        }
        path.pop();
    }
}

/// What differs between the controls and the same ones as they were.
pub fn changes(controls: &[Control], before: &[Control]) -> Vec<Setting> {
    let mut all = Vec::new();
    compare(controls, before, &mut Vec::new(), &mut all);
    all
}

fn compare(now: &[Control], before: &[Control], path: &mut Vec<Json>, all: &mut Vec<Setting>) {
    for (now, before) in now.iter().zip(before) {
        path.push(now.key.clone());
        match (&now.kind, &before.kind) {
            (Kind::Group(now), Kind::Group(before)) => compare(now, before, path, all),
            (now, before) if now != before => all.push(Setting {
                path: path.clone(),
                value: now.told(),
            }),
            _ => {}
        }
        path.pop();
    }
}

/// Takes what the story made of a text or an instance that was set.
pub fn correct(controls: &mut [Control], path: &[Json], value: &str) {
    let Some((key, rest)) = path.split_first() else {
        return;
    };
    let control = controls.iter_mut().find(|control| control.key == *key);
    match control.map(|control| &mut control.kind) {
        Some(Kind::Group(inner)) => correct(inner, rest, value),
        Some(Kind::Text(text)) => value.clone_into(text),
        Some(Kind::Object { path, .. }) => value.clone_into(path),
        _ => {}
    }
}

/// Sets a control by its name and a text, as on a command line. One in a group is named
/// after it: `Limits.Count`.
pub fn set(controls: &mut [Control], name: &str, text: &str) -> Result<(), String> {
    let names: Vec<String> = controls.iter().map(|each| each.name.clone()).collect();
    for control in controls {
        if control.name == name {
            let set = control.kind.parse(text);
            control.kind = set.map_err(|why| format!("the control {name}: {why}"))?;
            return Ok(());
        }
        let inside = name.strip_prefix(&control.name);
        let inside = inside.and_then(|rest| rest.strip_prefix('.'));
        if let (Some(rest), Kind::Group(inner)) = (inside, &mut control.kind) {
            return set(inner, rest, text);
        }
    }
    Err(match names.is_empty() {
        true => format!("there is no control {name}: the story has none"),
        false => format!("there is no control {name}, but: {}", names.join(", ")),
    })
}

impl Control {
    /// Whether it is not as the story has it.
    pub fn is_changed(&self) -> bool {
        match (&self.kind, &self.first) {
            (Kind::Group(inner), _) => inner.iter().any(Control::is_changed),
            (now, first) => now != first,
        }
    }

    /// Sets it, and all in it, as the story has it.
    pub fn reset(&mut self) {
        match &mut self.kind {
            Kind::Group(inner) => inner.iter_mut().for_each(Control::reset),
            kind => kind.clone_from(&self.first),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn story() -> Vec<Control> {
        read(&json!([
            { "name": "Title", "key": "Title", "type": "String", "value": "Shop" },
            { "name": "Width", "key": "Width", "type": "Slider", "value": 200, "min": 100, "max": 300 },
            { "name": "Open", "key": "Open", "type": "Boolean", "value": true },
            { "name": "Back", "key": "Back", "type": "RGBA", "value": [1, 0, 0, 0.5] },
            { "name": "Theme", "key": "Theme", "type": "Choose", "value": 1, "options": ["Dark", "Light"] },
            { "name": "Limits", "key": "Limits", "type": "Group", "controls": [
                { "name": "Count", "key": "Count", "type": "Number", "value": 3 },
            ] },
        ]))
    }

    #[test]
    fn what_was_set_is_kept_by_name_and_type() {
        let mut before = story();
        for (name, text) in [
            ("Title", "Changed"),
            ("Width", "280"),
            ("Theme", "Light"),
            ("Limits.Count", "1"),
        ] {
            set(&mut before, name, text).unwrap();
        }
        let mut same = story();
        keep(&mut same, &before);
        assert_eq!(same, before);
        let told: Vec<Json> = settings(&same).iter().map(|s| s.value.clone()).collect();
        assert_eq!(told, [json!("Changed"), json!(280.0), json!(2), json!(1.0)]);

        // The list is in another order, the range is narrower, and the text is a number now.
        let mut other = read(&json!([
            { "name": "Title", "key": "Title", "type": "Number", "value": 7 },
            { "name": "Width", "key": "Width", "type": "Slider", "value": 120, "min": 100, "max": 200 },
            { "name": "Theme", "key": "Theme", "type": "Choose", "value": 2, "options": ["Light", "Dark"] },
            { "name": "Limits", "key": "Limits", "type": "Group", "controls": [
                { "name": "Count", "key": "Count", "type": "Number", "value": 3 },
                { "name": "New", "key": "New", "type": "Number", "value": 9 },
            ] },
        ]));
        keep(&mut other, &before);
        let told = settings(&other);
        assert_eq!(
            told,
            [
                Setting {
                    path: vec![json!("Theme")],
                    value: json!(1)
                },
                Setting {
                    path: vec![json!("Limits"), json!("Count")],
                    value: json!(1.0)
                },
            ]
        );
    }

    #[test]
    fn a_new_default_is_taken_where_nobody_set_anything() {
        let before = story();
        let mut now = read(&json!([
            { "name": "Title", "key": "Title", "type": "String", "value": "Store" },
        ]));
        keep(&mut now, &before);
        assert_eq!(now[0].kind, Kind::Text("Store".to_owned()));
    }

    #[test]
    fn what_cannot_be_set_says_why() {
        let mut controls = story();
        for (name, text, why) in [
            ("Width", "900", "the most is 300"),
            ("Width", "wide", "no number"),
            ("Open", "yes", "`true` or `false`"),
            ("Theme", "Blue", "Dark, Light"),
            ("Back", "red", "#ff8800"),
            ("Limits", "3", "Count"),
            ("Limits.Most", "3", "Count"),
            ("Size", "3", "Title, Width"),
        ] {
            let said = set(&mut controls, name, text).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
        assert_eq!(controls, story());
        set(&mut controls, "Back", "#00ff00/0.25").unwrap();
        assert_eq!(controls[3].kind, Kind::Clear([0.0, 1.0, 0.0], 0.25));
        controls[3].reset();
        assert_eq!(controls, story());
    }

    #[test]
    fn only_what_changed_is_told() {
        let before = story();
        let mut now = story();
        set(&mut now, "Limits.Count", "5").unwrap();
        let told = changes(&now, &before);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].path, [json!("Limits"), json!("Count")]);
        correct(&mut now, &[json!("Title")], "SHOP");
        assert_eq!(now[0].kind, Kind::Text("SHOP".to_owned()));
    }
}
