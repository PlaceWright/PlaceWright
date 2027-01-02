//! The source map: which file each instance came from, as JSON for other programs. Its form
//! is that of `rojo sourcemap`, which the open-source Luau language server reads: a tree of
//! `name`, `className`, `filePaths` and `children`, the paths with `/` and from a folder.

use std::collections::HashSet;
use std::path::{Component, Path};

use placewright_core::{DataModel, InstanceId};

use crate::open::whole;
use crate::{is_project, project_file, Alone, Opened, Place, Source, Step};

/// What is left to write, the last first. A stack, so that depth costs no recursion.
enum Next {
    /// An instance, and whether one of the same parent is before it.
    Instance(InstanceId, bool),
    Text(&'static str),
}

/// Writes the source map of an opened place, with its paths from `folder`. Without
/// `everything` only scripts are in it, and what they are in.
///
/// `place` is what was opened. What is inside a model file is there with no path, as
/// only the instance at the top of a file is that file.
pub fn sourcemap(opened: &Opened, place: &Alone, folder: &Path, everything: bool) -> String {
    let model = &opened.model;
    let kept = (!everything).then(|| with_scripts(model));
    let root = model.root();
    let mut out = String::new();
    let mut left = vec![Next::Instance(root, false)];
    while let Some(next) = left.pop() {
        let (id, is_later) = match next {
            Next::Text(text) => {
                out.push_str(text);
                continue;
            }
            Next::Instance(id, is_later) => (id, is_later),
        };
        let (Ok(class), Ok(its)) = (model.class_name(id), model.name(id)) else {
            continue;
        };
        if is_later {
            out.push(',');
        }
        out.push_str("{\"name\":");
        out.push_str(&quoted(if id == root { &place.name } else { &its }));
        out.push_str(",\"className\":");
        out.push_str(&quoted(&class));
        let source = opened.sources.get(&id);
        let mut paths = source.map_or_else(Vec::new, |source| files(source, folder));
        if id == root && is_project(&place.place) {
            paths.push(quoted(&from(folder, &whole(&project_file(&place.place)))));
        }
        if !paths.is_empty() {
            out.push_str(",\"filePaths\":[");
            out.push_str(&paths.join(","));
            out.push(']');
        }
        let mut children = model.children(id).unwrap_or_default();
        if let Some(kept) = &kept {
            children.retain(|child| kept.contains(child));
        }
        if children.is_empty() {
            out.push('}');
            continue;
        }
        out.push_str(",\"children\":[");
        left.push(Next::Text("]}"));
        let children = children.into_iter().enumerate().rev();
        left.extend(children.map(|(index, child)| Next::Instance(child, index > 0)));
    }
    out.push('\n');
    out
}

/// The scripts, and all that they are in.
fn with_scripts(model: &DataModel) -> HashSet<InstanceId> {
    let mut kept = HashSet::new();
    for id in model.descendants(model.root()).unwrap_or_default() {
        if model.is_a(id, "LuaSourceContainer") != Ok(true) {
            continue;
        }
        let mut next = Some(id);
        while let Some(id) = next.filter(|id| kept.insert(*id)) {
            next = model.parent(id).ok().flatten();
        }
    }
    kept
}

/// The files that an instance is, and not those it is only named in or is a part of: its
/// text before its meta file, as they were laid over each other.
fn files(source: &Source, folder: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    for origin in source.origins() {
        let is_whole = match &origin.place {
            Place::File => !origin.file.is_dir(),
            Place::Model(way) => way.is_empty(),
            // A project's tree is under that one field.
            Place::Json(steps) => steps.is_empty() || *steps == [Step::from("tree")],
            Place::FileName | Place::JsonName(_) => false,
        };
        if is_whole {
            let path = quoted(&from(folder, &origin.file));
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    paths
}

/// The way from a folder to a file, or the file's whole path if it is on another drive.
fn from(folder: &Path, file: &Path) -> String {
    let (folder, parts): (Vec<Component<'_>>, Vec<Component<'_>>) =
        (folder.components().collect(), file.components().collect());
    let same = folder.iter().zip(&parts).take_while(|(a, b)| a == b);
    let same = same.count();
    if same == 0 {
        return file.to_string_lossy().replace('\\', "/");
    }
    let up = folder[same..].iter().map(|_| "..".into());
    let down = parts[same..]
        .iter()
        .map(|part| part.as_os_str().to_string_lossy());
    up.chain(down).collect::<Vec<_>>().join("/")
}

fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}
