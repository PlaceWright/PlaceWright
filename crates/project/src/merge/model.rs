//! The joined tree as a model file, binary or XML.

use std::collections::HashMap;

use placewright_place::write_dom;
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_types::{Ref, Variant};

use super::shape::{Got, Shape};
use super::version::{all_attributes, is_same, Key, Kind, Val, ROOT};
use super::{Merge, Side};
use crate::reader::ID;
use crate::views::called;
use crate::Problem;

const ATTRIBUTES: &str = "Attributes";

impl Merge {
    /// The file, or ours as it is where nothing of it is changed.
    pub(super) fn model(&self, unanswered: Side) -> Result<Vec<u8>, Problem> {
        let shape = self.shape(unanswered);
        let grounds = self.terrains.iter().map(|ground| ground.values(unanswered));
        let grounds: Vec<_> = grounds.collect();
        let mut made = WeakDom::new(InstanceBuilder::new("Folder"));
        let mut is_ours = true;
        let mut refs = HashMap::from([(ROOT, made.root_ref())]);
        let mut left = vec![ROOT];
        while let Some(node) = left.pop() {
            is_ours &= shape.children[node] == self.children_in(node, Side::Ours);
            for child in &shape.children[node] {
                let sides = [Side::Ours, Side::Theirs, Side::Common];
                let mut of = sides.into_iter().filter_map(|side| {
                    let item = self.nodes[*child].of[side as usize]?;
                    Some((side, &self.versions[side as usize].items[item]))
                });
                let (side, item) = of.next().expect("one version has it");
                let dom = &self.versions[side as usize].dom;
                let base = dom.get_by_ref(item.dom).expect("an instance of its file");
                let (class, name) = (self.class_of(*child, &shape), self.name_of(*child, &shape));
                is_ours &= side == Side::Ours && base.name == name && base.class.as_str() == class;
                let mut properties = base.properties.clone();
                let keys = self.all_keys(*child).into_iter();
                let keys: Vec<Key> = keys
                    .filter(|key| !matches!(key, Key::Name | Key::Class))
                    .collect();
                let mut are_attributes_same = true;
                for key in &keys {
                    let was = item.values.get(key);
                    let got = self.get(*child, key, unanswered);
                    let value = match &got {
                        // References are set once all are there.
                        Some(Got::Of(from, Val::Link(to, _))) => {
                            let to = self.of[*from as usize][*to];
                            let old = match was {
                                Some(Val::Link(to, _)) => Some(self.of[side as usize][*to]),
                                _ => None,
                            };
                            let text = self.link_text(key, to, &shape);
                            if matches!(key, Key::Attribute(_)) {
                                let before = old.and_then(|old| self.own_id(old, side));
                                are_attributes_same &= text.is_some() && before == text;
                            } else {
                                is_ours &= old == Some(to) && shape.is_there[to];
                            }
                            continue;
                        }
                        Some(Got::Of(from, _)) if *from == side => continue,
                        Some(Got::Of(_, Val::Value(value)) | Got::Made(Val::Value(value))) => {
                            Some(value.clone())
                        }
                        Some(Got::Ground(at)) => grounds[*at].get(key).cloned().flatten(),
                        _ => None,
                    };
                    let is_as_was = match (was, &value) {
                        (None, None) => true,
                        (Some(was), Some(value)) => {
                            let now = Val::Value(value.clone());
                            is_same(key, (&class, was), (&class, &now))
                        }
                        _ => false,
                    };
                    if is_as_was {
                        continue;
                    }
                    is_ours = false;
                    if let Key::Property(name) = key {
                        properties.retain(|stored, _| {
                            stored.as_str() != name && called(&base.class, stored) != name
                        });
                        properties.extend(value.map(|value| (name.as_str().into(), value)));
                    } else {
                        are_attributes_same = false;
                    }
                }
                are_attributes_same &= !shape.given.contains_key(child);
                if !are_attributes_same {
                    is_ours = false;
                    let all = self.attributes(*child, &keys, &shape);
                    properties.remove(&ATTRIBUTES.into());
                    if let Some(all) = all {
                        properties.insert(ATTRIBUTES.into(), all);
                    }
                }
                let builder = InstanceBuilder::new(class.as_str())
                    .with_name(name)
                    .with_properties(properties);
                refs.insert(*child, made.insert(refs[&node], builder));
                left.push(*child);
            }
        }
        if is_ours && !self.versions[1].bytes.is_empty() {
            return Ok(self.versions[1].bytes.clone());
        }
        for (node, id) in &refs {
            let links = self.links(*node, unanswered).into_iter();
            let links: HashMap<Key, usize> = links.map(|(key, .., to)| (key, to)).collect();
            let Some(instance) = made.get_by_ref_mut(*id) else {
                continue;
            };
            instance
                .properties
                .retain(|_, value| !matches!(value, Variant::Ref(_)));
            for (key, to) in links {
                if let Key::Property(name) = key {
                    let to = refs.get(&to).copied().unwrap_or(Ref::none());
                    instance.properties.insert(name.as_str().into(), to.into());
                }
            }
        }
        let Kind::Dom(format) = self.versions[1].kind else {
            return Err(self.unreadable("it is not a model file"));
        };
        let top = made.root().children().to_vec();
        write_dom(&made, &top, format).map_err(|why| self.unreadable(&why))
    }

    /// The id that an instance has in one version.
    fn own_id(&self, node: usize, side: Side) -> Option<String> {
        let item = self.nodes[node].of[side as usize]?;
        self.versions[side as usize].items[item].ids[0].clone()
    }

    /// The text of an attribute that makes a reference. None where what it is to is gone.
    pub(super) fn link_text(&self, key: &Key, to: usize, shape: &Shape) -> Option<String> {
        let by_id = matches!(key, Key::Attribute(_)) && shape.is_there[to];
        by_id.then(|| self.id_of(to, shape)).flatten()
    }

    fn attributes(&self, node: usize, keys: &[Key], shape: &Shape) -> Option<Variant> {
        let mut all: Vec<(String, Variant)> = Vec::new();
        for key in keys {
            let Key::Attribute(name) = key else { continue };
            let value = match self.get(node, key, shape.unanswered) {
                Some(Got::Of(side, Val::Link(to, _))) => {
                    let to = self.of[side as usize][*to];
                    self.link_text(key, to, shape).map(Variant::from)
                }
                Some(Got::Of(_, Val::Value(value)) | Got::Made(Val::Value(value))) => {
                    Some(value.clone())
                }
                _ => None,
            };
            all.extend(value.map(|value| (name.clone(), value)));
        }
        if let Some(given) = shape.given.get(&node) {
            all.push((ID.to_owned(), given.as_str().into()));
        }
        (!all.is_empty()).then(|| all_attributes(all.into_iter()))
    }
}
