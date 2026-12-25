//! Gives each place of a game its id, from what the places' scripts say.
//!
//! The strongest clue is used first, and each place matched leaves fewer ids and fewer
//! places for the next, so the clues are gone through again after every match:
//!
//! 1. a comparison with `game.PlaceId` in a script only one place has;
//! 2. with two places, the id the other one teleports to;
//! 3. the names beside ids, set against the files' names, then against what the places
//!    hold and which place players start in;
//! 4. a table of ids every place has, which says there are no others;
//! 5. what is left: a place is not an id it teleports to.

use std::collections::{BTreeMap, BTreeSet};

use super::names::{alike, plain_words, words, words_of_files, ALIKE, SAME, WITHIN};
use super::{Confidence, Evidence, How, IdUse, LeftOver, PlaceGuess, Solution};

/// What is known of one place.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    /// The place file's name without its extension.
    pub file: &'a str,
    /// Whether players start in it.
    pub start: bool,
    /// The names of what is directly in its services.
    pub contents: &'a [String],
    pub evidence: &'a Evidence,
    /// The id the developer has given it, which is not doubted: the others are worked
    /// out round it.
    pub settled: Option<u64>,
}

/// The names of the place players start in, when no file is named so.
const START_WORDS: [&str; 6] = ["lobby", "hub", "main", "menu", "start", "spawn"];

/// Works out the id of each place. No two are given the same one.
pub fn solve(places: &[Facts<'_>]) -> Solution {
    let mut solver = Solver::new(places);
    solver.settle();
    if places.len() == 1 && places[0].settled.is_none() {
        solver.guesses[0] = Some(PlaceGuess {
            id: Some((crate::project::ONLY_ID, Confidence::Any)),
            why: "the game has one place, so every teleport goes to it".to_owned(),
        });
    }
    while solver.by_comparison() || solver.by_two() || solver.by_names() || solver.by_what_is_left()
    {
    }
    solver.finish()
}

struct Solver<'a> {
    places: &'a [Facts<'a>],
    guesses: Vec<Option<PlaceGuess>>,
    /// The ids no place has yet, each with the names it is kept under.
    ids: BTreeMap<u64, Vec<(String, Vec<String>)>>,
    /// For each place, the ids its own scripts teleport to, with where.
    goes_to: Vec<BTreeMap<u64, String>>,
    files: Vec<Vec<String>>,
    conflicts: Vec<String>,
}

impl<'a> Solver<'a> {
    fn new(places: &'a [Facts<'a>]) -> Solver<'a> {
        let mut ids: BTreeMap<u64, Vec<(String, Vec<String>)>> = BTreeMap::new();
        let mut goes_to = Vec::new();
        let files: Vec<&str> = places.iter().map(|place| place.file).collect();
        let files = words_of_files(&files);
        for (n, place) in places.iter().enumerate() {
            let mut to = BTreeMap::new();
            for used in &place.evidence.uses {
                let names = ids.entry(used.id).or_default();
                // A name of plain words alone, as `gamePlaceId`, says something only when it
                // is the id's own and a file has those very words.
                if let Some(name) = used.names.first() {
                    let words = plain_words(name);
                    let known = names.iter().any(|(_, known)| *known == words);
                    if !known && !words.is_empty() && files.contains(&words) {
                        names.push((name.clone(), words));
                    }
                }
                // The nearest name that says anything: those after it are of more than
                // this id.
                let mut said = used.names.iter().map(|name| (name, words(name)));
                if let Some((name, words)) = said.find(|(_, words)| !words.is_empty()) {
                    if !names.iter().any(|(_, known)| *known == words) {
                        names.push((name.clone(), words));
                    }
                }
                let goes = matches!(used.how, How::Teleport(_));
                if goes && used.exact && !is_shared(places, n, used) {
                    to.entry(used.id).or_insert_with(|| used.at.clone());
                }
            }
            goes_to.push(to);
        }
        Solver {
            places,
            guesses: vec![None; places.len()],
            ids,
            goes_to,
            files,
            conflicts: Vec::new(),
        }
    }

    fn settle(&mut self) {
        for (n, place) in self.places.iter().enumerate() {
            if let Some(id) = place.settled {
                self.give(n, id, Confidence::Sure, "it is the id given".to_owned());
            }
        }
    }

    fn give(&mut self, place: usize, id: u64, sure: Confidence, why: String) {
        self.ids.remove(&id);
        self.guesses[place] = Some(PlaceGuess {
            id: Some((id, sure)),
            why,
        });
    }

    /// The places with no id yet.
    fn open(&self) -> Vec<usize> {
        let all = 0..self.places.len();
        all.filter(|&n| self.guesses[n].is_none()).collect()
    }

    /// The places with no id yet that an id may be of: none that teleports to it.
    fn may_be(&self, id: u64) -> Vec<usize> {
        let mut open = self.open();
        open.retain(|&n| !self.goes_to[n].contains_key(&id));
        open
    }

    // ----- 1. A comparison -----

    fn by_comparison(&mut self) -> bool {
        // The ids each place alone compares its own with, and where.
        let mut compared: Vec<BTreeMap<u64, String>> = Vec::new();
        for (n, place) in self.places.iter().enumerate() {
            let mut ids = BTreeMap::new();
            for used in &place.evidence.uses {
                if used.how == How::Compared && used.exact && !is_shared(self.places, n, used) {
                    ids.entry(used.id).or_insert_with(|| used.at.clone());
                }
            }
            compared.push(ids);
        }
        for n in self.open() {
            let mut ids = compared[n].clone();
            ids.retain(|id, _| self.ids.contains_key(id));
            let one = ids.len() == 1;
            if !one {
                // Of several, those it teleports to are other places'.
                ids.retain(|id, _| !self.goes_to[n].contains_key(id));
            }
            let mut left = ids.iter();
            let (Some((&id, at)), None) = (left.next(), left.next()) else {
                continue;
            };
            let also = (0..self.places.len()).find(|&m| m != n && compared[m].contains_key(&id));
            if let Some(m) = also {
                let conflict = format!(
                    "{} and {} each compare game.PlaceId with {id} in a script the other does \
                     not have, so it is not taken as either's",
                    self.places[n.min(m)].file,
                    self.places[n.max(m)].file
                );
                if !self.conflicts.contains(&conflict) {
                    self.conflicts.push(conflict);
                }
                continue;
            }
            let (sure, why) = if one {
                (
                    Confidence::Sure,
                    format!("a script only this place has compares game.PlaceId with it ({at})"),
                )
            } else {
                (
                    Confidence::Likely,
                    format!(
                        "of the ids its own scripts compare game.PlaceId with, it is the one they \
                         do not teleport to ({at})"
                    ),
                )
            };
            self.give(n, id, sure, why);
            return true;
        }
        false
    }

    // ----- 2. Two places -----

    fn by_two(&mut self) -> bool {
        if self.places.len() != 2 {
            return false;
        }
        for n in self.open() {
            let other = 1 - n;
            let to = &self.goes_to[other];
            let fits = |id: &&u64| self.ids.contains_key(id) && !self.goes_to[n].contains_key(id);
            let mut left = to.keys().filter(fits);
            let (Some(&id), None) = (left.next(), left.next()) else {
                continue;
            };
            let mut why = format!("the other place teleports to it ({})", to[&id]);
            let mut sure = Confidence::Likely;
            if self.likeness(id, other).0 > self.likeness(id, n).0 {
                sure = Confidence::Guess;
                why.push_str(", though its name is more like that place's file");
            } else if to.len() > 1 {
                sure = Confidence::Guess;
                why.push_str(", and to no other id this place may have");
            }
            self.give(n, id, sure, why);
            return true;
        }
        false
    }

    // ----- 3. Names -----

    /// How alike an id's names and a place's file name are, and the name most alike.
    fn likeness(&self, id: u64, place: usize) -> (u8, &str) {
        let names = self.ids.get(&id).into_iter().flatten();
        let alike = names.map(|(name, words)| (alike(words, &self.files[place]), name.as_str()));
        alike
            .reduce(|a, b| if b.0 > a.0 { b } else { a })
            .unwrap_or((0, ""))
    }

    fn by_names(&mut self) -> bool {
        for least in [SAME, WITHIN, ALIKE] {
            if let Some((id, n)) = self.only_pair(|this, id, n| this.likeness(id, n).0 >= least) {
                let name = self.likeness(id, n).1.to_owned();
                let sure = if least == ALIKE {
                    Confidence::Guess
                } else {
                    Confidence::Likely
                };
                let why = format!("the scripts call it `{name}`, as the file is called");
                self.give(n, id, sure, why);
                return true;
            }
        }
        // What the place holds, when one alone holds something of that very name.
        let contents: Vec<Vec<Vec<String>>> = self
            .places
            .iter()
            .map(|place| place.contents.iter().map(|name| words(name)).collect())
            .collect();
        let held = |this: &Self, id: u64, n: usize| -> Option<(String, String)> {
            this.ids[&id].iter().find_map(|(name, words)| {
                let at = contents[n]
                    .iter()
                    .position(|held| alike(words, held) == SAME)?;
                Some((name.clone(), this.places[n].contents[at].clone()))
            })
        };
        if let Some((id, n)) = self.only_pair(|this, id, n| held(this, id, n).is_some()) {
            if let Some((name, held)) = held(self, id, n) {
                let why = format!("the scripts call it `{name}`, and this place holds `{held}`");
                self.give(n, id, Confidence::Guess, why);
                return true;
            }
        }
        let start = |this: &Self, id: u64| {
            let mut names = this.ids[&id].iter();
            let name =
                names.find(|(_, words)| words.iter().any(|w| START_WORDS.contains(&w.as_str())));
            name.map(|(name, _)| name.clone())
        };
        let is_start =
            |this: &Self, id, n: usize| this.places[n].start && start(this, id).is_some();
        if let Some((id, n)) = self.only_pair(is_start) {
            let name = start(self, id).unwrap_or_default();
            let why = format!("the scripts call it `{name}`, and players start in this place");
            self.give(n, id, Confidence::Guess, why);
            return true;
        }
        false
    }

    /// The first id and place that fit each other and nothing else.
    fn only_pair(&self, fits: impl Fn(&Self, u64, usize) -> bool) -> Option<(u64, usize)> {
        let mut of_place: BTreeMap<usize, Vec<u64>> = BTreeMap::new();
        let mut of_id: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for &id in self.ids.keys() {
            for n in self.may_be(id) {
                if fits(self, id, n) {
                    of_place.entry(n).or_default().push(id);
                    of_id.entry(id).or_default().push(n);
                }
            }
        }
        of_place.into_iter().find_map(|(n, ids)| match ids[..] {
            [id] if of_id[&id].len() == 1 => Some((id, n)),
            _ => None,
        })
    }

    // ----- 4 and 5. What is left -----

    /// The ids left of a table every place has, when it has one for each place and every
    /// id given so far is in it.
    fn shared_table(&self) -> Option<BTreeSet<u64>> {
        let mut tables: BTreeMap<u64, (BTreeSet<usize>, BTreeSet<u64>)> = BTreeMap::new();
        for (n, place) in self.places.iter().enumerate() {
            for used in &place.evidence.uses {
                if let Some(table) = used.table {
                    let (places, ids) = tables.entry(table).or_default();
                    places.insert(n);
                    ids.insert(used.id);
                }
            }
        }
        let count = self.places.len();
        let given = || self.guesses.iter().flatten().filter_map(|guess| guess.id);
        let (_, mut ids) = tables.into_values().find(|(places, ids)| {
            places.len() == count
                && ids.len() == count
                && given().all(|(id, sure)| sure == Confidence::Any || ids.contains(&id))
        })?;
        ids.retain(|id| self.ids.contains_key(id));
        Some(ids)
    }

    fn by_what_is_left(&mut self) -> bool {
        let open = self.open();
        if open.is_empty() || self.ids.is_empty() || self.places.len() < 2 {
            return false;
        }
        let table = self.shared_table();
        let left: Vec<u64> = match &table {
            Some(table) => table.iter().copied().collect(),
            None => self.ids.keys().copied().collect(),
        };
        let (sure, of) = match table {
            Some(_) => (Confidence::Likely, " of a table of ids every place has"),
            None => (Confidence::Guess, ""),
        };
        let all_go = |id: &u64| self.goes_to.iter().any(|to| to.contains_key(id));
        // A place that may have one of the ids left alone, when there are ids for all.
        if left.len() >= open.len() {
            for &n in &open {
                let mut fits = left.iter().filter(|id| !self.goes_to[n].contains_key(id));
                if let (Some(&id), None) = (fits.next(), fits.next()) {
                    let why = if left.len() == 1 {
                        format!("it is the only id left{of}")
                    } else {
                        format!("it is the only id left{of} that this place does not teleport to")
                    };
                    self.give(n, id, sure, why);
                    return true;
                }
            }
        }
        // An id that only one place may have, and one of that place's alone.
        for &n in &open {
            let only: Vec<u64> = left
                .iter()
                .copied()
                .filter(|id| all_go(id) && self.may_be(*id) == [n])
                .collect();
            if let [id] = only[..] {
                let why = format!("it is an id left{of} that every other place teleports to");
                self.give(n, id, sure, why);
                return true;
            }
        }
        // Nothing teleports to where players start.
        let start = open.iter().copied().find(|&n| self.places[n].start);
        let mut unreached = left.iter().filter(|id| !all_go(id));
        if let (Some(n), Some(&id), None) = (start, unreached.next(), unreached.next()) {
            // Without a teleport to any other place it would only be the last id named.
            if self.goes_to.iter().any(|to| !to.is_empty()) {
                let why = "nothing teleports to it, so it is probably where players start";
                self.give(n, id, Confidence::Guess, why.to_owned());
                return true;
            }
        }
        false
    }

    // ----- The end -----

    fn finish(mut self) -> Solution {
        let untold = self.places.iter().any(|p| !p.evidence.untold.is_empty());
        let left: Vec<u64> = self.ids.keys().copied().collect();
        // A number no place has and no script names.
        let mut taken: BTreeSet<u64> = left.iter().copied().collect();
        taken.extend(self.guesses.iter().flatten().filter_map(|g| Some(g.id?.0)));
        let mut free = (1..).filter(|id| !taken.contains(id));
        for n in self.open() {
            let fits: Vec<String> = left
                .iter()
                .filter(|id| !self.goes_to[n].contains_key(id))
                .map(u64::to_string)
                .collect();
            self.guesses[n] = Some(if !fits.is_empty() {
                PlaceGuess {
                    id: None,
                    why: format!("the scripts do not say which it is of {}", fits.join(", ")),
                }
            } else if untold {
                PlaceGuess {
                    id: None,
                    why: "no id the scripts name is this place's, and one that is made as they \
                          run may be"
                        .to_owned(),
                }
            } else {
                PlaceGuess {
                    id: free.next().map(|id| (id, Confidence::Any)),
                    why: "no script names this place, so any number of its own does".to_owned(),
                }
            });
        }
        let left_over = self.ids.iter().map(|(&id, names)| {
            let mut at = Vec::new();
            for place in self.places {
                for used in place.evidence.uses.iter().filter(|used| used.id == id) {
                    let line = match self.places.len() {
                        1 => used.at.clone(),
                        _ => format!("{}: {}", place.file, used.at),
                    };
                    if !at.contains(&line) {
                        at.push(line);
                    }
                }
            }
            LeftOver {
                id,
                name: names.first().map(|(name, _)| name.clone()),
                at,
            }
        });
        Solution {
            left_over: left_over.collect(),
            places: self.guesses.into_iter().flatten().collect(),
            conflicts: self.conflicts,
        }
    }
}

/// Whether the script that uses an id is in another place too, so that it says nothing
/// of this one.
fn is_shared(places: &[Facts<'_>], place: usize, used: &IdUse) -> bool {
    used.script.is_some_and(|script| {
        places
            .iter()
            .enumerate()
            .any(|(n, other)| n != place && other.evidence.scripts.contains(&script))
    })
}
