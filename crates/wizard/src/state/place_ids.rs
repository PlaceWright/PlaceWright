//! The ids of the game's places: what the packager works out from their scripts, and
//! what the developer types in its stead.
//!
//! An id the developer has not typed is the packager's guess, worked out again whenever
//! the places or the ids typed change. A game of one place needs none, and is asked for
//! none.

use placewright_packager::place_ids::{self, Confidence, LeftOver, Solution};
use placewright_packager::project::{NO_ID, ONLY_ID};

use super::{capitalise, Wizard};

/// The ids of the places, beside the project.
#[derive(Default)]
pub(super) struct PlaceIds {
    /// What the developer typed for each place, in the project's order; none where the
    /// id is the packager's guess.
    typed: Vec<Option<String>>,
    /// What the scripts alone say.
    alone: Solution,
    /// What they say with the ids typed taken as right.
    around: Solution,
    untold: Vec<String>,
}

/// One place's id, as the Places step shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceId {
    /// What its field holds: what was typed, or the guess.
    pub text: String,
    /// Whether the developer typed it.
    pub typed: bool,
    /// What the scripts say, with how sure that is; none when they do not tell.
    pub guess: Option<(u64, Confidence)>,
    /// Why they say so, or why they do not tell, in a sentence.
    pub why: String,
    /// What is wrong with it, if it cannot be used as it is.
    pub problem: Option<String>,
}

impl Wizard {
    /// Whether the places need ids at all: a game of one does not.
    pub fn needs_place_ids(&self) -> bool {
        self.project.places.len() > 1
    }

    /// A place's id and what the scripts say of it.
    pub fn place_id(&self, index: usize) -> Option<PlaceId> {
        let id = self.project.places.get(index)?.id;
        let typed = self.ids.typed.get(index)?;
        let said = match typed {
            Some(_) => &self.ids.alone,
            None => &self.ids.around,
        };
        let guess = said.places.get(index)?;
        let text = match (typed, id) {
            (Some(text), _) => text.clone(),
            (None, NO_ID) => String::new(),
            (None, id) => id.to_string(),
        };
        let same = |place: &&placewright_packager::PlaceEntry| place.id == id;
        let problem = if !self.needs_place_ids() {
            None
        } else if text.trim().is_empty() {
            Some("This place has no id. Type the one teleports name it by.".to_owned())
        } else if let Err(why) = place_ids::check_id(&text) {
            Some(capitalise(&why))
        } else if self.project.places.iter().filter(same).count() > 1 {
            Some(format!(
                "Another place has the id {id} too. Give each place its own."
            ))
        } else {
            None
        };
        Some(PlaceId {
            text,
            typed: typed.is_some(),
            guess: guess.id,
            why: capitalise(&guess.why),
            problem,
        })
    }

    /// Takes what is typed as a place's id, whatever it is so far: what is wrong with it
    /// is in [`Wizard::place_id`], and stops the step.
    pub fn type_place_id(&mut self, index: usize, text: &str) {
        if let Some(typed) = self.ids.typed.get_mut(index) {
            *typed = Some(text.to_owned());
            self.changed = true;
            self.place_ids_changed();
        }
    }

    /// Puts the packager's guess back in place of what was typed.
    pub fn use_guessed_id(&mut self, index: usize) {
        if let Some(typed) = self.ids.typed.get_mut(index) {
            *typed = None;
            self.changed = true;
            self.place_ids_changed();
        }
    }

    /// The teleports whose place cannot be told from the scripts, with why.
    pub fn untold_teleports(&self) -> &[String] {
        &self.ids.untold
    }

    /// The ids the scripts name that no place has.
    pub fn ids_of_no_place(&self) -> Vec<&LeftOver> {
        let given = |id| self.project.places.iter().any(|place| place.id == id);
        let left = self.ids.around.left_over.iter();
        left.filter(|left| !given(left.id)).collect()
    }

    /// Where the scripts speak against each other.
    pub fn place_id_conflicts(&self) -> &[String] {
        &self.ids.alone.conflicts
    }

    /// Takes the ids an opened project gives as the developer's own. Whether any place
    /// had none.
    pub(super) fn take_ids_given(&mut self) -> bool {
        let several = self.needs_place_ids();
        let places = &self.project.places;
        let given = places.iter().map(|place| match place.id {
            NO_ID => None,
            // What a game of one place has unasked.
            ONLY_ID if !several => None,
            id => Some(id.to_string()),
        });
        self.ids.typed = given.collect();
        let missing = several && places.iter().any(|place| place.id == NO_ID);
        self.work_out_ids();
        missing
    }

    /// A place was added at the end.
    pub(super) fn place_id_added(&mut self) {
        self.ids.typed.push(None);
        self.work_out_ids();
    }

    pub(super) fn place_id_removed(&mut self, index: usize) {
        self.ids.typed.remove(index);
        self.work_out_ids();
    }

    /// The ids are to be worked out again, and the uses of assets, which name the place
    /// they are in, listed again.
    pub(super) fn place_ids_changed(&mut self) {
        self.work_out_ids();
        // A folder that cannot be read is told of by the notice it sets.
        let _ = self.look_at_assets();
    }

    /// Gives every place its id: the one typed, or what the scripts say with those taken
    /// as right.
    fn work_out_ids(&mut self) {
        let typed: Vec<Option<u64>> = self
            .ids
            .typed
            .iter()
            .map(|typed| place_ids::check_id(typed.as_ref()?).ok())
            .collect();
        self.ids.alone = place_ids::of_project(&self.project, &self.reports, &[]);
        self.ids.around = place_ids::of_project(&self.project, &self.reports, &typed);
        self.ids.untold = place_ids::untold(&self.project, &self.reports);
        let one = self.project.places.len() == 1;
        let guesses = self.ids.around.places.iter().map(|guess| guess.id);
        let places = self.project.places.iter_mut();
        for ((place, guess), typed) in places.zip(guesses).zip(&self.ids.typed) {
            place.id = match (typed, guess) {
                (Some(text), _) if !one => place_ids::check_id(text).unwrap_or(NO_ID),
                (Some(text), _) => place_ids::check_id(text).unwrap_or(ONLY_ID),
                (None, Some((id, _))) => id,
                (None, None) => NO_ID,
            };
        }
    }
}
