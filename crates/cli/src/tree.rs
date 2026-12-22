//! `placewright-cli tree <place> [--properties]`: prints the instance tree.
//!
//! One instance per line as `[Class] Name`, indented two spaces per level; the
//! services are at the left edge and the root is not printed. With `--properties`, each
//! property that is explicitly set follows its instance as `Name = value`, one level
//! deeper, sorted by name, before the instance's children.

use std::fmt::Write;

use placewright_core::value::{CFrame, UDim};
use placewright_core::{DataModel, InstanceId, Value};

use crate::CliError;

/// Runs the command with the arguments after `tree`.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let mut properties = false;
    let mut place = None;
    for arg in args {
        match arg.as_str() {
            "--properties" => properties = true,
            flag if flag.starts_with('-') => {
                return Err(CliError::usage(format!("tree: unknown option `{flag}`")));
            }
            path if place.is_none() => place = Some(path),
            extra => {
                return Err(CliError::usage(format!(
                    "tree: unexpected argument `{extra}`"
                )));
            }
        }
    }
    let Some(place) = place else {
        return Err(CliError::usage("tree: no place file given"));
    };
    let (model, report) = crate::load_place(place)?;
    crate::print(&render(&model, properties))?;
    crate::note_skipped(&report);
    Ok(())
}

/// The whole tree as text, in the format the module describes.
pub(crate) fn render(model: &DataModel, properties: bool) -> String {
    let mut out = String::new();
    // Instances still to print, with their depth. A stack, so depth costs no recursion.
    let mut pending: Vec<(InstanceId, usize)> = Vec::new();
    let push_children = |pending: &mut Vec<_>, id, depth| {
        let children = model.children(id).unwrap_or_default();
        pending.extend(children.into_iter().rev().map(|child| (child, depth)));
    };
    push_children(&mut pending, model.root(), 0);
    while let Some((id, depth)) = pending.pop() {
        let (Ok(class), Ok(name)) = (model.class_name(id), model.name(id)) else {
            continue;
        };
        // Writing to a String cannot fail.
        let _ = writeln!(out, "{:indent$}[{class}] {name}", "", indent = depth * 2);
        if properties {
            if let Ok(set) = model.properties(id) {
                let mut set: Vec<(&str, &Value)> = set.collect();
                set.sort_unstable_by_key(|(name, _)| *name);
                for (name, value) in set {
                    let value = format_value(model, value);
                    let _ = writeln!(
                        out,
                        "{:indent$}{name} = {value}",
                        "",
                        indent = depth * 2 + 2
                    );
                }
            }
        }
        push_children(&mut pending, id, depth + 1);
    }
    out
}

/// A number, as short as it can be written. Properties are mostly 32-bit floats held
/// as 64-bit ones; a value that fits a 32-bit float exactly prints as that float, so
/// 0.8 prints as `0.8` and not as `0.800000011920929`.
fn number(n: f64) -> String {
    let narrow = n as f32;
    if f64::from(narrow) == n {
        format!("{narrow}")
    } else {
        format!("{n}")
    }
}

fn list(numbers: &[f32]) -> String {
    let parts: Vec<String> = numbers.iter().map(|n| format!("{n}")).collect();
    parts.join(", ")
}

/// A colour as whole bytes where it is that to within float rounding, else as its
/// floats. Files hold most colours as floats that were bytes once.
fn color(c: &[f32; 3]) -> String {
    let byte = |channel: f32| {
        let scaled = (channel * 255.0).round();
        let close = (scaled / 255.0 - channel).abs() < 1e-6;
        ((0.0..=255.0).contains(&scaled) && close).then_some(scaled)
    };
    match (byte(c[0]), byte(c[1]), byte(c[2])) {
        (Some(r), Some(g), Some(b)) => format!("rgb({r}, {g}, {b})"),
        _ => format!("Color3({})", list(c)),
    }
}

fn udim(u: &UDim) -> String {
    format!("{}, {}", u.scale, u.offset)
}

/// One value on one line. The same value always prints the same way.
pub(crate) fn format_value(model: &DataModel, value: &Value) -> String {
    match value {
        Value::Nil => "nil".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Number(n) => number(*n),
        Value::String(s) => format!("{s:?}"),
        Value::Bytes(bytes) => format!("<{} bytes>", bytes.len()),
        Value::Vector2(v) => format!("({})", list(v)),
        Value::Vector3(v) => format!("({})", list(v)),
        Value::CFrame(cf) => {
            if cf.rotation == CFrame::IDENTITY.rotation {
                format!("CFrame({})", list(&cf.position))
            } else {
                format!(
                    "CFrame({}; {})",
                    list(&cf.position),
                    list(&cf.rotation.concat())
                )
            }
        }
        Value::Color3(c) => color(c),
        Value::Enum(item) => {
            let classes = model.class_db();
            match classes.enum_item(&item.enum_name, item.value) {
                Some(known) => format!("Enum.{}.{}", item.enum_name, known.name),
                None => format!("Enum.{}:{}", item.enum_name, item.value),
            }
        }
        Value::Instance(None) => "nil".to_owned(),
        Value::Instance(Some(id)) => match model.full_name(*id) {
            Ok(path) => format!("-> {path}"),
            Err(_) => "-> <gone>".to_owned(),
        },
        Value::UDim(u) => format!("UDim({})", udim(u)),
        Value::UDim2(u) => format!("UDim2({}, {})", udim(&u.x), udim(&u.y)),
        Value::NumberRange(r) => format!("NumberRange({}, {})", r.min, r.max),
        Value::Rect(r) => format!("Rect({}, {})", list(&r.min), list(&r.max)),
        Value::NumberSequence(points) => {
            let parts: Vec<String> = points
                .iter()
                .map(|k| list(&[k.time, k.value, k.envelope]))
                .collect();
            format!("NumberSequence({})", parts.join("; "))
        }
        Value::ColorSequence(points) => {
            let parts: Vec<String> = points
                .iter()
                .map(|k| format!("{} {}", k.time, color(&k.color)))
                .collect();
            format!("ColorSequence({})", parts.join("; "))
        }
        Value::Content(None) => "Content()".to_owned(),
        Value::Content(Some(uri)) => format!("Content({uri:?})"),
        Value::Font(font) => format!("Font({:?}, {}, {:?})", font.family, font.weight, font.style),
        Value::PhysicalProperties(None) => "PhysicalProperties(default)".to_owned(),
        Value::PhysicalProperties(Some(p)) => format!(
            "PhysicalProperties({})",
            list(&[
                p.density,
                p.friction,
                p.elasticity,
                p.friction_weight,
                p.elasticity_weight
            ])
        ),
        Value::NumberSequenceKeypoint(_)
        | Value::ColorSequenceKeypoint(_)
        | Value::TweenInfo(_)
        | Value::Other(_) => format!("<{}>", value.type_name()),
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use placewright_core::{ClassDb, ClassTags, PropertyInfo, ValueType};

    use super::*;

    fn model() -> DataModel {
        let service = ClassTags {
            service: true,
            ..ClassTags::default()
        };
        let mut classes = ClassDb::builder();
        classes
            .add_class("Workspace", None, service)
            .add_class("Lighting", None, service)
            .add_class("Part", None, ClassTags::default())
            .add_property("Part", PropertyInfo::new("Anchored", ValueType::Bool))
            .add_enum("Material", [("Plastic", 256)]);
        let mut model = DataModel::new(Rc::new(classes.build()));
        let workspace = model.create_service("Workspace").unwrap();
        model.create_service("Lighting").unwrap();
        let part = model.create_unchecked("Part").unwrap();
        model.set_parent(part, Some(workspace)).unwrap();
        model.set_unchecked(part, "Name", "Floor".into()).unwrap();
        let child = model.create_unchecked("Part").unwrap();
        model.set_parent(child, Some(part)).unwrap();
        let mut set = |name: &str, value: Value| model.set_unchecked(part, name, value).unwrap();
        set("Size", Value::Vector3([2048.0, 16.0, 2048.0]));
        set("Anchored", Value::Bool(true));
        set("Transparency", Value::Number(f64::from(0.8_f32)));
        set("Material", Value::enum_item("Material", 256));
        set("Odd", Value::enum_item("Material", 7));
        set("Color", Value::Color3([91.0 / 255.0; 3]));
        set("Glow", Value::Color3([2.0, 0.5, 0.0]));
        set("Other", Value::Instance(Some(child)));
        set("Text", "a \"b\"\n".into());
        model
    }

    #[test]
    fn the_tree_alone() {
        let expected =
            "[Workspace] Workspace\n  [Part] Floor\n    [Part] Part\n[Lighting] Lighting\n";
        assert_eq!(render(&model(), false), expected);
    }

    #[test]
    fn the_tree_with_properties() {
        let expected = "\
[Workspace] Workspace
  [Part] Floor
    Anchored = true
    Color = rgb(91, 91, 91)
    Glow = Color3(2, 0.5, 0)
    Material = Enum.Material.Plastic
    Odd = Enum.Material:7
    Other = -> Workspace.Floor.Part
    Size = (2048, 16, 2048)
    Text = \"a \\\"b\\\"\\n\"
    Transparency = 0.8
    [Part] Part
[Lighting] Lighting
";
        assert_eq!(render(&model(), true), expected);
    }

    #[test]
    fn numbers_print_short() {
        assert_eq!(number(196.2_f32.into()), "196.2");
        assert_eq!(number(0.1), "0.1");
        assert_eq!(number(-500.0), "-500");
        assert_eq!(number(1.0 / 3.0), "0.3333333333333333");
    }
}
