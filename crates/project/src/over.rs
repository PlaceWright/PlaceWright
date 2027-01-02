//! Lays a project over a place file, as Rojo syncs one into a place that is open in Studio:
//! what both have is the place's with what the project states of it changed, and what the
//! project does not know of is kept or removed as it says.

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use placewright_core::ClassDb;
use placewright_place::read_dom;
use rbx_dom_weak::{Instance, WeakDom};
use rbx_types::{Ref, Variant};

use crate::source::{Place, Source};
use crate::views::{called, set_over};
use crate::{Problem, Project};

/// How many of the instances that are left out a warning names.
const NAMED: usize = 3;

/// A service's or a model's instances on both sides that are one: most often one of each.
/// A project or a place may state a service twice.
struct Pair {
    ours: Vec<Ref>,
    theirs: Vec<Ref>,
}

/// Lays the project over the place in `bytes`, which is the file `world`: the project that
/// is left has all of both, with each of the two's instances under its own number.
///
/// It is done before anything is converted, so that the tree that is made of it and the
/// place file that is are of one place.
pub(crate) fn lay(
    mut project: Project,
    world: &Path,
    bytes: &[u8],
    classes: &ClassDb,
) -> Result<Project, Problem> {
    let mut place = read_dom(bytes).map_err(|why| crate::open::not_a_world(world, &why))?;
    project.of_world = sources_of(&place, world);
    let pairs = pair(&mut project, &mut place, world);

    // Of several that are one, the last is where more is added, as it is read last.
    let same: HashMap<Ref, Ref> = pairs
        .iter()
        .filter_map(|pair| Some((pair, *pair.theirs.last()?)))
        .flat_map(|(pair, theirs)| pair.ours.iter().map(move |id| (*id, theirs)))
        .collect();
    let mut left = vec![(project.root, place.root_ref())];
    while let Some((ours, theirs)) = left.pop() {
        let instance = project.dom.get_by_ref(ours);
        let children = instance.map(|instance| instance.children().to_vec());
        for id in children.unwrap_or_default() {
            match same.get(&id) {
                Some(to) => left.push((id, *to)),
                None => project.dom.transfer(id, &mut place, theirs),
            }
        }
    }
    for pair in pairs.iter().filter(|pair| !pair.theirs.is_empty()) {
        for id in &pair.ours {
            let Some(ours) = project.dom.get_by_ref_mut(*id) else {
                continue;
            };
            let (name, stated) = (ours.name.clone(), std::mem::take(&mut ours.properties));
            let to = same[id];
            if let Some(mut source) = project.sources.remove(id) {
                let names = stated.keys().map(|name| called(&ours.class, name));
                source.say_of_model(names);
                project.of_world.entry(to).or_default().join(source);
            }
            for id in &pair.theirs {
                let Some(theirs) = place.get_by_ref_mut(*id) else {
                    continue;
                };
                theirs.name.clone_from(&name);
                set_over(theirs, stated.clone(), classes);
            }
        }
    }
    let all: Vec<Ref> = place.descendants().map(Instance::referent).collect();
    for id in &all {
        let Some(instance) = place.get_by_ref(*id) else {
            continue;
        };
        let refers = instance.properties.iter();
        let refers = refers.filter_map(|(name, value)| match value {
            Variant::Ref(to) => {
                let now = same.get(to).unwrap_or(to);
                let there = place.get_by_ref(*now).is_some();
                let now = if there { *now } else { Ref::none() };
                (now != *to).then_some((*name, now))
            }
            _ => None,
        });
        let refers: Vec<_> = refers.collect();
        if let Some(instance) = place.get_by_ref_mut(*id) {
            for (name, to) in refers {
                instance.properties.insert(name, Variant::Ref(to));
            }
        }
    }
    project.root = place.root_ref();
    project.dom = place;
    project.files.insert(world.to_owned());
    Ok(project)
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
