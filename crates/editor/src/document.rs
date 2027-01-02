//! The place being looked at, and how it is opened.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use placewright_core::DataModel;
use placewright_place::SkipReason;
pub use placewright_project::name_of;

/// A place that is open.
pub struct Document {
    path: PathBuf,
    name: String,
    pub model: DataModel,
    /// Another for every opening, so that what is kept of one is not taken for another's.
    serial: u64,
}

impl Document {
    pub fn new(path: PathBuf, model: DataModel) -> Document {
        static OPENED: AtomicU64 = AtomicU64::new(1);
        Document {
            name: name_of(&path),
            path,
            model,
            serial: OPENED.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// The place file or the project folder it was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn name(&self) -> String {
        self.name.clone()
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }
}

/// Opens a place, with a warning for each thing in it that is left out. This is the one way
/// in, whatever a place is kept as.
pub fn open(path: &Path) -> Result<(Document, Vec<String>), String> {
    let classes = Rc::new(placewright_classdata::class_db());
    let alone = placewright_project::alone(path);
    let mut opened = alone.open(&classes).map_err(|why| why.to_string())?;
    let unions = placewright_native::loose::mesh_unions(&mut opened.model, &alone.assets);
    let mut warnings: Vec<String> = opened
        .skipped
        .iter()
        .map(|skipped| {
            let why = match skipped.reason {
                SkipReason::NotAService => "it is not a service",
                SkipReason::UnknownClass => "its class is not known",
            };
            format!("[{}] {} is left out: {why}", skipped.class, skipped.name)
        })
        .collect();
    warnings.extend(opened.warnings.iter().map(ToString::to_string));
    let boxes = unions.boxes.iter();
    warnings.extend(boxes.map(|(name, why)| format!("{name} is shown as its box: {why}")));
    Ok((Document::new(path.to_owned(), opened.model), warnings))
}
