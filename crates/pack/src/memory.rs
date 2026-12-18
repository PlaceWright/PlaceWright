//! A [`Fetch`] over files held in memory: a pack made at startup, and tests.

use std::collections::HashMap;
use std::rc::Rc;

use crate::fetch::{Fetch, FetchError, Reply, Span};

/// Serves files from memory, answering at once.
#[derive(Clone, Debug, Default)]
pub struct MemoryFetch {
    files: HashMap<String, Rc<[u8]>>,
}

impl MemoryFetch {
    pub fn new() -> MemoryFetch {
        MemoryFetch::default()
    }

    /// Holds a file at a location.
    pub fn insert(&mut self, location: &str, bytes: Vec<u8>) {
        self.files.insert(location.to_owned(), bytes.into());
    }

    /// Holds each of a folder's files at `<folder>/<path>`.
    pub fn insert_folder(&mut self, folder: &str, files: Vec<(String, Vec<u8>)>) {
        for (path, bytes) in files {
            self.insert(&format!("{folder}/{path}"), bytes);
        }
    }
}

impl Fetch for MemoryFetch {
    fn fetch(&mut self, location: &str, span: Option<Span>, reply: Reply) {
        let Some(file) = self.files.get(location) else {
            reply.send(Err(FetchError::NotFound));
            return;
        };
        let len = file.len() as u64;
        let (start, end) = match span {
            None => (0, len),
            Some(Span::At { start, len: want }) => (start.min(len), (start + want).min(len)),
            Some(Span::Last { len: want }) => (len.saturating_sub(want), len),
        };
        reply.send(Ok(file[start as usize..end as usize].to_vec()));
    }
}
