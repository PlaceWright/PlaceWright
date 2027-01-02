//! Lays a project over a place file, as Rojo syncs one into a place that is open in Studio:
//! what both have is the place's with what the project states of it changed, and what the
//! project does not know of is kept or removed as it says.

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use placewright_classdata::script_name;
use placewright_core::{ClassDb, InstanceId};
use placewright_place::{load_dom, load_dom_over, read_dom, Skipped};
use rbx_dom_weak::{Instance, WeakDom};
use rbx_types::Ref;

use crate::source::{Place, Source};
use crate::{Loaded, Problem, Project};

/// How many of the instances that are left out a warning names.
const NAMED: usize = 3;

/// A service's or a model's instances on both sides that are one: most often one of each.
/// A project or a place may state a service twice.
struct Pair {
    ours: Vec<Ref>,
    theirs: Vec<Ref>,
}

/// Lays the project over the place in `bytes`, which is the file `world`. Gives what was
/// left out of the place as well.
pub(crate) fn lay(
    mut project: Project,
    world: &Path,
    bytes: &[u8],
    classes: &Rc<ClassDb>,
) -> Result<(Loaded, Vec<Skipped>), Problem> {
    let mut place = read_dom(bytes).map_err(|why| crate::open::not_a_world(world, &why))?;
    let mut sources = sources_of(&place, world);
    let pairs = pair(&mut project, &mut place, world);

    // What the project states goes in place of what the file does, whole: an attribute or a
    // tag that only the file has is gone. A view of another property, as `Position`, leaves
    // that one, and is set over it below.
    for pair in &pairs {
        let stated = pair
            .ours
            .iter()
            .filter_map(|id| project.dom.get_by_ref(*id));
        let stated: Vec<&str> = stated.flat_map(names_of).collect();
        for id in &pair.theirs {
            if let Some(instance) = place.get_by_ref_mut(*id) {
                let class = instance.class;
                instance
                    .properties
                    .retain(|name, _| !stated.contains(&called(&class, name)));
            }
        }
    }

    let failed = |file: &Path, why: placewright_place::Error| {
        let what = format!("the place's tree could not be made: {why}");
        Problem::new(file, None, what, "Correct what it names")
    };
    let top = place.root().children().to_vec();
    let base = load_dom(&place, &top, classes).map_err(|why| failed(world, why))?;
    let made: HashMap<Ref, InstanceId> = base.instances.iter().copied().collect();
    let mut same = HashMap::new();
    for pair in &pairs {
        let theirs = pair.theirs.iter().find_map(|id| made.get(id));
        if let Some(theirs) = theirs {
            same.extend(pair.ours.iter().map(|id| (*id, *theirs)));
        }
    }

    let mut known: HashMap<InstanceId, Source> = HashMap::new();
    for (from, id) in &base.instances {
        if let Some(source) = sources.remove(from) {
            known.entry(*id).or_default().join(source);
        }
    }
    for id in same.keys() {
        if let (Some(source), Some(instance)) =
            (project.sources.get_mut(id), project.dom.get_by_ref(*id))
        {
            source.say_of_model(names_of(instance));
        }
    }
    let root = project.dom.get_by_ref(project.root);
    let top = root
        .map(|root| root.children().to_vec())
        .unwrap_or_default();
    let over = load_dom_over(&project.dom, &top, base.model, &same);
    let skipped = base.skipped.into_iter().map(|(_, left)| left).collect();
    project.files.insert(world.to_owned());
    Ok((project.finish(over, known)?, skipped))
}

fn called<'a>(class: &str, name: &'a str) -> &'a str {
    script_name(class, name).unwrap_or(name)
}

fn names_of(instance: &Instance) -> impl Iterator<Item = &str> {
    let names = instance.properties.keys();
    names.map(|name| called(&instance.class, name.as_str()))
}

/// Every instance of a place file, with where it is there.
fn sources_of(place: &WeakDom, world: &Path) -> HashMap<Ref, Source> {
    let file: Rc<Path> = world.into();
    let mut sources = HashMap::new();
    let mut left = vec![(place.root_ref(), Vec::new())];
    while let Some((id, way)) = left.pop() {
        let Some(instance) = place.get_by_ref(id) else {
            continue;
        };
        for (index, child) in instance.children().iter().enumerate() {
            let way = [way.as_slice(), &[index]].concat();
            let mut source = Source::default();
            source.add(file.clone(), Place::Model(way.clone()));
            sources.insert(*child, source);
            left.push((*child, way));
        }
    }
    sources
}

/// Finds which instances of the two are one, and takes out of the place what the project
/// does not know of where it says so.
fn pair(project: &mut Project, place: &mut WeakDom, world: &Path) -> Vec<Pair> {
    let children = |dom: &WeakDom, of: &[Ref]| -> Vec<Ref> {
        let of = of.iter().filter_map(|id| dom.get_by_ref(*id));
        of.flat_map(|instance| instance.children().iter().copied())
            .collect()
    };
    // A service is known by its class. One that the project does not know of stays,
    // whatever it says: no place is without it.
    let services = children(place, &[place.root_ref()]);
    let mut pairs: Vec<Pair> = Vec::new();
    for id in children(&project.dom, &[project.root]) {
        let class = |dom: &WeakDom, id: Ref| dom.get_by_ref(id).map(|instance| instance.class);
        let ours = class(&project.dom, id);
        if let Some(pair) = pairs
            .iter_mut()
            .find(|pair| class(&project.dom, pair.ours[0]) == ours)
        {
            pair.ours.push(id);
            continue;
        }
        let theirs = services.iter().copied();
        pairs.push(Pair {
            ours: vec![id],
            theirs: theirs.filter(|id| class(place, *id) == ours).collect(),
        });
    }
    let mut next = 0;
    while let Some(pair) = pairs.get(next) {
        next += 1;
        let mut unknown = children(place, &pair.theirs);
        let ours = pair.ours.clone();
        for id in children(&project.dom, &ours) {
            let Some(instance) = project.dom.get_by_ref(id) else {
                continue;
            };
            let is_it = |other: &Ref| {
                let other = place.get_by_ref(*other);
                other.is_some_and(|other| {
                    other.name == instance.name && other.class == instance.class
                })
            };
            // The first of several alike is the first of theirs, and so on.
            if let Some(at) = unknown.iter().position(is_it) {
                pairs.push(Pair {
                    ours: vec![id],
                    theirs: vec![unknown.remove(at)],
                });
            }
        }
        let keeps = |id: &Ref| project.sources.get(id).is_some_and(Source::keeps);
        if ours.iter().any(keeps) {
            continue;
        }
        // Studio lets nobody take the terrain away.
        unknown.retain(|id| {
            let instance = place.get_by_ref(*id);
            instance.is_some_and(|instance| instance.class.as_str() != "Terrain")
        });
        if let Some(warning) = removes(project, &ours, place, &unknown, world) {
            project.warnings.push(warning);
        }
        for id in unknown {
            place.destroy(id);
        }
    }
    pairs
}

/// A warning of what is left out of the place only because a node of a project file has a
/// `$path`. That is Rojo's rule, and takes a whole world away from who forgets it.
fn removes(
    project: &Project,
    ours: &[Ref],
    place: &WeakDom,
    unknown: &[Ref],
    world: &Path,
) -> Option<Problem> {
    let id = *ours.first()?;
    let source = project.sources.get(&id)?;
    let origin = source.origins().last()?;
    let is_node = crate::open::is_project_file(&origin.file);
    if unknown.is_empty() || !is_node || source.keeps_unknown.is_some() {
        return None;
    }
    let names = unknown.iter().filter_map(|id| place.get_by_ref(*id));
    let mut names: Vec<String> = names
        .take(NAMED)
        .map(|instance| format!("\"{}\"", instance.name))
        .collect();
    if unknown.len() > NAMED {
        names.push(format!("{} more", unknown.len() - NAMED));
    }
    let what = format!(
        "{} has a `$path`, so what only {} has in it is left out: {}",
        project.dom.full_path_of(id, "."),
        world.display(),
        names.join(", ")
    );
    let fix = "Add \"$ignoreUnknownInstances\": true there to keep it, or false to say that it \
               is meant";
    Some(Problem::new(&origin.file, None, what, fix))
}
