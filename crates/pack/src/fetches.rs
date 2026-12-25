//! What the loaders of one game were asked for and what became of it, told by all of them
//! to one place.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

/// The most the assets fetched ahead of need may hold, in bytes, before the one fetched
/// first is let go.
const MOST_AHEAD: usize = 128 * 1024 * 1024;

/// How far the fetch of an asset has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchState {
    Loading,
    Come,
    /// It cannot be had.
    Failed,
}

/// Where a game's loaders say what they fetch. A copy is the same place.
#[derive(Clone, Default)]
pub struct Fetches(Rc<RefCell<Told>>);

#[derive(Default)]
struct Told {
    states: HashMap<String, FetchState>,
    changes: Vec<(String, FetchState)>,
    /// How many loaders wait for each asset.
    pending: HashMap<String, usize>,
    /// What was fetched ahead of need and no loader has asked for since, oldest first.
    ahead: VecDeque<(String, Vec<u8>)>,
    held: usize,
}

impl Fetches {
    /// How far the asset an id names has come, or `None` if nobody asked for it.
    pub fn state(&self, id: &str) -> Option<FetchState> {
        self.0.borrow().states.get(id).copied()
    }

    /// The assets whose state changed since the last call, in the order they did.
    pub fn take_changes(&self) -> Vec<(String, FetchState)> {
        std::mem::take(&mut self.0.borrow_mut().changes)
    }

    /// How many assets are asked for and have not come.
    pub fn pending(&self) -> usize {
        self.0.borrow().pending.len()
    }

    /// Keeps an asset fetched ahead of need, for the first loader that asks for it.
    pub fn keep(&self, id: String, bytes: Vec<u8>) {
        let mut told = self.0.borrow_mut();
        told.ahead.retain(|(kept, _)| *kept != id);
        told.ahead.push_back((id, bytes));
        told.held = told.ahead.iter().map(|(_, bytes)| bytes.len()).sum();
        while told.held > MOST_AHEAD {
            let gone = told.ahead.pop_front();
            told.held -= gone.map_or(told.held, |(_, bytes)| bytes.len());
        }
    }

    /// Takes an asset that was fetched ahead of need.
    pub(crate) fn take(&self, id: &str) -> Option<Vec<u8>> {
        let mut told = self.0.borrow_mut();
        let at = told.ahead.iter().position(|(kept, _)| kept == id)?;
        let (_, bytes) = told.ahead.remove(at)?;
        told.held -= bytes.len();
        Some(bytes)
    }

    pub(crate) fn begun(&self, id: &str) {
        let mut told = self.0.borrow_mut();
        *told.pending.entry(id.to_owned()).or_default() += 1;
        // One that has come once does not go back for another loader's sake.
        if told.states.get(id) != Some(&FetchState::Come) {
            told.set(id, FetchState::Loading);
        }
    }

    pub(crate) fn ended(&self, id: &str, came: bool) {
        let mut told = self.0.borrow_mut();
        if let Some(left) = told.pending.get_mut(id) {
            *left -= 1;
            if *left == 0 {
                told.pending.remove(id);
            }
        }
        let state = if came {
            FetchState::Come
        } else {
            FetchState::Failed
        };
        told.set(id, state);
    }
}

impl Told {
    fn set(&mut self, id: &str, state: FetchState) {
        if self.states.insert(id.to_owned(), state) != Some(state) {
            self.changes.push((id.to_owned(), state));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Loader, Location, MemoryFetch, PackBuilder, Side};

    fn loaders() -> (Fetches, Loader, Loader) {
        let mut builder = PackBuilder::new();
        builder.add("placewright://a", Kind::Image, vec![1, 2, 3]);
        let pack = builder.build("b", Side::Client.into()).unwrap();
        let fetches = Fetches::default();
        let loader = || {
            let mut fetch = MemoryFetch::new();
            fetch.insert_folder("p", pack.folder());
            Loader::new(Box::new(fetch), Location::Folder("p".to_owned())).report_to(&fetches)
        };
        (fetches.clone(), loader(), loader())
    }

    #[test]
    fn every_loader_tells_the_same_place() {
        let (fetches, mut one, mut two) = loaders();
        assert_eq!(fetches.state("placewright://a"), None);
        one.request("placewright://a");
        two.request("placewright://a");
        two.request("placewright://none");
        assert_eq!(fetches.pending(), 2);
        assert_eq!(fetches.state("placewright://a"), Some(FetchState::Loading));
        one.poll(0.0);
        assert_eq!(fetches.pending(), 2);
        two.poll(0.0);
        assert_eq!(fetches.pending(), 0);
        let told = |id: &str, state| (id.to_owned(), state);
        assert_eq!(
            fetches.take_changes(),
            [
                told("placewright://a", FetchState::Loading),
                told("placewright://none", FetchState::Loading),
                told("placewright://a", FetchState::Come),
                told("placewright://none", FetchState::Failed),
            ]
        );
        assert_eq!(fetches.take_changes(), []);
    }

    #[test]
    fn what_was_fetched_ahead_is_given_once_without_a_fetch() {
        let (fetches, mut one, _) = loaders();
        fetches.keep("placewright://ahead".to_owned(), vec![7]);
        one.request("placewright://ahead");
        let came = one.poll(0.0);
        assert_eq!(came[0].result, Ok(vec![7]));
        // It is in no pack, so the next time it is not had.
        one.request("placewright://ahead");
        assert!(one.poll(0.0)[0].result.is_err());
        // The first kept is let go first.
        fetches.keep("x".to_owned(), vec![0; MOST_AHEAD]);
        fetches.keep("y".to_owned(), vec![0; 10]);
        assert_eq!(fetches.take("x"), None);
        assert_eq!(fetches.take("y"), Some(vec![0; 10]));
    }
}
