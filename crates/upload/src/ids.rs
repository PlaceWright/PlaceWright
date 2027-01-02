//! The ids of a project's assets in place of their paths.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use placewright_core::value::asset::{project_path, reference_to};
use placewright_native::asset_lock::{Lock, To};
use placewright_packager::assets::{id_of_file, Files};
use placewright_packager::naming::{why_not, Form, Turn};

use crate::plan::{items, Item, State, Sums};

/// The id each file of a project has with one owner, for
/// [`naming::in_tree`](placewright_packager::naming::in_tree), which puts them in a place
/// that is written out, and [`naming::in_sources`](placewright_packager::naming::in_sources),
/// which puts them in the source files.
pub struct Ids {
    to: Option<To>,
    items: BTreeMap<String, Item>,
    /// The ids of files that are named for them.
    numbered: BTreeSet<u64>,
    older: RefCell<BTreeSet<String>>,
}

impl Ids {
    /// With no owner, as of a project that has uploaded nothing, no file has an id but
    /// those named for theirs.
    pub fn of(files: &Files, lock: &Lock, to: Option<To>, sums: &mut Sums) -> Ids {
        let nobody = (Lock::default(), To::User(0));
        let (lock, of) = to.map_or((&nobody.0, nobody.1), |to| (lock, to));
        let items = items(files, lock, of, sums).into_iter();
        Ids {
            to,
            items: items.map(|item| (item.file.clone(), item)).collect(),
            numbered: files.by_id.keys().copied().collect(),
            older: RefCell::default(),
        }
    }

    /// What is to become of a reference: a path becomes the id its file has, and stays
    /// where it has none, with why. Any other reference is not asked of.
    pub fn turn(&self, reference: &str, form: Form) -> Turn {
        let Some(path) = project_path(reference) else {
            return Turn::Other;
        };
        if form != Form::Whole {
            return Turn::Stays(why_not(form).to_owned());
        }
        let number = id_of_file(Path::new(path)).filter(|_| !path.contains('/'));
        if let Some(id) = number.filter(|id| self.numbered.contains(id)) {
            return Turn::To(reference_to(id));
        }
        let Some(item) = self.items.get(path) else {
            return Turn::Stays("the assets folder has no such file".to_owned());
        };
        match item.id {
            Some(id) => {
                let as_it_is = matches!(item.state, State::Uploaded { .. });
                if !as_it_is {
                    self.older.borrow_mut().insert(path.to_owned());
                }
                Turn::To(reference_to(id))
            }
            None => Turn::Stays(match &item.state {
                State::NotUploaded => match self.to {
                    Some(to) => format!("it is not uploaded to {to}"),
                    None => State::NotUploaded.to_string(),
                },
                state => state.to_string(),
            }),
        }
    }

    /// The files whose id was put in a path's place though it is of what they held before,
    /// each with where it stands.
    pub fn older(&self) -> Vec<(String, State)> {
        let older = self.older.borrow();
        let state = |path: &String| Some((path.clone(), self.items.get(path)?.state.clone()));
        older.iter().filter_map(state).collect()
    }
}
