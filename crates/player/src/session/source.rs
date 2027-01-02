//! A game played from its source: one place by itself, or the places of a
//! `placewright.toml`, which its players go between.

use std::path::Path;
use std::rc::Rc;

use placewright_native::loose;
use placewright_pack::PackBuilder;
use placewright_place::Unions;
use placewright_project::{Alone, Problem};
use placewright_roles::{GameId, PlaceId};
use placewright_view::join::{Target, GAME, PLACE};

use super::pack::around;

/// One place of a game played from its source.
#[derive(Clone, Debug)]
pub struct SourcePlace {
    pub id: PlaceId,
    /// The most players a server of it takes, if the game says.
    pub most: Option<usize>,
    pub alone: Alone,
}

#[derive(Clone, Debug)]
pub struct Source {
    pub game: GameId,
    /// One at least: the one that is played first, and then the others.
    places: Vec<SourcePlace>,
}

impl Source {
    /// What a path names: a `placewright.toml`, or a folder with one, and of it the place
    /// `place` or else the start place; or a place by itself, which has no id. With a `copy`
    /// it is the place that is a copy of, played as it is there.
    pub fn read(path: &Path, place: Option<u64>, copy: Option<&Path>) -> Result<Source, String> {
        let copied = copy.map(placewright_project::place_copied).transpose();
        let copied = copied.map_err(|why| why.to_string())?;
        let is_copied = |alone: &Alone| {
            let same = |place| placewright_project::is_same(&alone.place, place);
            copied.as_deref().is_some_and(same)
        };
        let lacks = || {
            let of = copied.as_deref().unwrap_or(Path::new("")).display();
            format!(
                "`{}` has no place `{of}`, which the copy is of",
                path.display()
            )
        };
        let Some(file) = placewright_project::game_file(path) else {
            if place.is_some() {
                let words = "`--place` is for a placewright.toml, which has several places";
                return Err(words.to_owned());
            }
            let mut alone = placewright_project::alone(path);
            if copy.is_some() && !is_copied(&alone) {
                return Err(lacks());
            }
            alone.copy = copy.map(Path::to_owned);
            return Ok(Source::alone(alone));
        };
        let game = placewright_project::game(&file).map_err(|why| why.to_string())?;
        let start = match place {
            _ if copy.is_some() => (game.places.iter())
                .position(|place| is_copied(&place.alone))
                .ok_or_else(lacks)?,
            None => game.start,
            Some(id) => (game.places.iter())
                .position(|place| place.id == id)
                .ok_or_else(|| format!("`{}` has no place {id}", file.display()))?,
        };
        // One with no id cannot be gone to, so it is there only to be played first.
        let first = game.places[start].id;
        let mut places = game.places;
        let mut played = places.swap_remove(start);
        played.alone.copy = copy.map(Path::to_owned);
        places.retain(|place| place.id != first && place.id != 0);
        places.insert(0, played);
        let places = places.into_iter().map(|place| SourcePlace {
            id: PlaceId(place.id),
            most: place.most_players,
            alone: place.alone,
        });
        Ok(Source {
            game: GameId(game.id),
            places: places.collect(),
        })
    }

    /// A place by itself.
    pub fn alone(alone: Alone) -> Source {
        let place = SourcePlace {
            id: PLACE,
            most: None,
            alone,
        };
        Source {
            game: GAME,
            places: vec![place],
        }
    }

    /// The place that is played first.
    pub fn first(&self) -> &SourcePlace {
        &self.places[0]
    }

    pub fn places(&self) -> &[SourcePlace] {
        &self.places
    }

    /// What a player who joins asks for.
    pub fn target(&self) -> Target {
        Target {
            game: self.game,
            place: self.first().id,
        }
    }

    /// The place of this id.
    pub fn place(&self, id: PlaceId) -> Result<&SourcePlace, String> {
        let place = self.places.iter().find(|place| place.id == id);
        place.ok_or_else(|| format!("the game has no place {id}"))
    }

    /// What the places are called, each with its id.
    pub fn named(&self) -> Vec<(String, u64)> {
        let all = self.places.iter();
        all.map(|place| (place.alone.name.clone(), place.id.0))
            .collect()
    }

    /// Adds what its places show to the engine's own pack.
    pub fn add_to(&self, builder: &mut PackBuilder) -> Result<(), String> {
        let said = |problem: Problem| problem.to_string();
        for SourcePlace { alone, .. } in &self.places {
            // A place is opened again only for its unions, of which most places have none.
            // One that is not played now and cannot be opened is told of when it is gone to.
            let first = std::ptr::eq(alone, &self.first().alone);
            let unions = match unions_of(alone) {
                Ok(unions) => unions,
                Err(why) if first => return Err(said(why)),
                Err(_) => continue,
            };
            loose::add_unions(builder, &unions);
        }
        let first = around(&self.first().alone);
        loose::add_place_of(builder, &first, &self.named(), &Unions::default())
    }
}

fn unions_of(alone: &Alone) -> Result<Unions, Problem> {
    if !alone.may_hold_unions()? {
        return Ok(Unions::default());
    }
    let classes = Rc::new(placewright_classdata::class_db());
    let mut opened = alone.open(&classes)?;
    let mut unions = loose::mesh_unions(&mut opened.model, &alone.assets);
    unions.meshes.extend(opened.unions.meshes);
    Ok(unions)
}
