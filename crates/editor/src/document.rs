//! The place being looked at, and how it is opened.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use placewright_core::DataModel;
use placewright_place::SkipReason;

/// A place that is open.
pub struct Document {
    path: PathBuf,
    pub model: DataModel,
    /// Another for every opening, so that what is kept of one is not taken for another's.
    serial: u64,
}

impl Document {
    pub fn new(path: PathBuf, model: DataModel) -> Document {
        static OPENED: AtomicU64 = AtomicU64::new(1);
        Document {
            path,
            model,
            serial: OPENED.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// The file it was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn name(&self) -> String {
        name_of(&self.path)
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }
}

/// What a place is called: its file's name without the ending.
pub fn name_of(path: &Path) -> String {
    let name = path.file_stem().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Opens a place, with a warning for each thing in it that is left out. This is the one way
/// in, whatever a place is kept as.
pub fn open(path: &Path) -> Result<(Document, Vec<String>), String> {
    let classes = Rc::new(placewright_classdata::class_db());
    let (model, report, unions) = placewright_native::loose::open(path, &classes)?;
    let mut warnings: Vec<String> = report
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
    let boxes = unions.boxes.iter();
    warnings.extend(boxes.map(|(name, why)| format!("{name} is shown as its box: {why}")));
    Ok((Document::new(path.to_owned(), model), warnings))
}
