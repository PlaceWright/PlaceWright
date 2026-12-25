//! Making a pack.

use std::collections::BTreeMap;
use std::fmt;

use crate::bundle::{Trailer, TRAILER_LEN};
use crate::encoding;
use crate::hash::Hash;
use crate::image::Effort;
use crate::index::{Asset, GameOptions, Index, Kind, Piece, Place, Saves, Side, Sides, VERSION};
use crate::{piece_path, INDEX_PATH};

/// Gathers assets for a pack.
#[derive(Clone, Debug, Default)]
pub struct PackBuilder {
    assets: BTreeMap<String, (Kind, Vec<u8>)>,
    aliases: BTreeMap<String, String>,
    game: Option<String>,
    game_id: u64,
    places: Vec<Place>,
    saves: Option<Saves>,
    options: GameOptions,
    plain: bool,
    effort: Effort,
}

/// Why a pack cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteError {
    /// An alias names an id no asset has.
    Alias { reference: String, id: String },
    /// An id cannot be written in an index: it is empty, or holds a line break.
    Id(String),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Alias { reference, id } => {
                write!(
                    f,
                    "`{reference}` is to stand for `{id}`, which the pack does not hold"
                )
            }
            WriteError::Id(id) => write!(f, "`{id:?}` cannot be a content id"),
        }
    }
}

impl std::error::Error for WriteError {}

fn writable(id: &str) -> bool {
    !id.is_empty() && !id.contains(['\n', '\r']) && !id.starts_with(' ')
}

impl PackBuilder {
    pub fn new() -> PackBuilder {
        PackBuilder::default()
    }

    /// Adds an asset under a content id, replacing one of the same id.
    pub fn add(&mut self, id: &str, kind: Kind, bytes: Vec<u8>) {
        self.assets.insert(id.to_owned(), (kind, bytes));
    }

    /// Stores every piece as it is, uncompressed: for a pack made in memory as a program
    /// starts, where the time to compress is worth more than the room.
    pub fn store_plain(&mut self) {
        self.plain = true;
    }

    /// How hard pieces are compressed: [`Effort::Small`] unless this says otherwise.
    pub fn set_effort(&mut self, effort: Effort) {
        self.effort = effort;
    }

    /// Names the game the pack is for. The name must be one line.
    pub fn set_game(&mut self, name: &str) {
        self.game = Some(name.to_owned());
    }

    /// Says the game's id and its places, of which one is the start.
    pub fn set_places(&mut self, game: u64, places: Vec<Place>) {
        self.game_id = game;
        self.places = places;
    }

    /// Says where the game's player side keeps a player's saves. The folder must be
    /// one line.
    pub fn set_saves(&mut self, saves: Saves) {
        self.saves = Some(saves);
    }

    /// Says how the game's window is.
    pub fn set_options(&mut self, options: GameOptions) {
        self.options = options;
    }

    /// Has `reference` stand for the asset `id`.
    pub fn alias(&mut self, reference: &str, id: &str) {
        self.aliases.insert(reference.to_owned(), id.to_owned());
    }

    /// The assets of one kind it has so far, each by every name it goes by.
    pub fn named(&self, kind: Kind) -> impl Iterator<Item = (Vec<&str>, &[u8])> {
        let of_kind = self.assets.iter().filter(move |(_, asset)| asset.0 == kind);
        of_kind.map(|(id, (_, bytes))| {
            let aliases = self.aliases.iter().filter(move |(_, to)| *to == id);
            let mut names = vec![id.as_str()];
            names.extend(aliases.map(|(name, _)| name.as_str()));
            (names, bytes.as_slice())
        })
    }

    /// The pack, made for one build and the given sides. Assets of kinds those sides
    /// do not carry are left out.
    pub fn build(&self, build: &str, sides: Sides) -> Result<Pack, WriteError> {
        let mut pieces = BTreeMap::new();
        let mut stored = BTreeMap::new();
        let mut assets = BTreeMap::new();
        if let Some(game) = self.game.as_ref().filter(|game| !writable(game)) {
            return Err(WriteError::Id(game.clone()));
        }
        if let Some(saves) = self
            .saves
            .as_ref()
            .filter(|saves| !writable(saves.folder()))
        {
            return Err(WriteError::Id(saves.folder().to_owned()));
        }
        for (id, (kind, bytes)) in &self.assets {
            if !writable(id) {
                return Err(WriteError::Id(id.clone()));
            }
            if !kind.sides().meet(sides) {
                continue;
            }
            let (bytes_stored, encoding) =
                encoding::encode(bytes, self.plain || kind.is_compressed(), self.effort);
            let hash = Hash::of(&bytes_stored);
            pieces.insert(
                hash,
                Piece {
                    hash,
                    stored_size: bytes_stored.len() as u64,
                    encoding,
                    size: bytes.len() as u64,
                    offset: None,
                },
            );
            stored.insert(hash, bytes_stored);
            assets.insert(
                id.clone(),
                Asset {
                    kind: *kind,
                    piece: hash,
                },
            );
        }
        let mut aliases = BTreeMap::new();
        for (reference, id) in &self.aliases {
            if !writable(reference) {
                return Err(WriteError::Id(reference.clone()));
            }
            match self.assets.get(id) {
                None => {
                    return Err(WriteError::Alias {
                        reference: reference.clone(),
                        id: id.clone(),
                    })
                }
                Some(_) if assets.contains_key(id) => {
                    aliases.insert(reference.clone(), id.clone());
                }
                Some(_) => {}
            }
        }
        Ok(Pack {
            index: Index {
                build: build.to_owned(),
                sides,
                game: self.game.clone(),
                game_id: self.game_id,
                places: self.places.clone(),
                saves: self.saves.clone(),
                options: self.options,
                pieces,
                assets,
                aliases,
            },
            pieces: stored,
        })
    }
}

/// A pack in memory: its index and each piece's stored bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    pub index: Index,
    pub pieces: BTreeMap<Hash, Vec<u8>>,
}

impl Pack {
    /// The pack one side is given.
    pub fn subset(&self, side: Side) -> Pack {
        let index = self.index.subset(side);
        let pieces = self
            .pieces
            .iter()
            .filter(|(hash, _)| index.pieces.contains_key(hash))
            .map(|(hash, bytes)| (*hash, bytes.clone()))
            .collect();
        Pack { index, pieces }
    }

    /// The files of the pack laid out as a folder: each path from the folder, and
    /// its bytes. The index comes first.
    pub fn folder(&self) -> Vec<(String, Vec<u8>)> {
        let mut index = self.index.clone();
        for piece in index.pieces.values_mut() {
            piece.offset = None;
        }
        let mut files = vec![(INDEX_PATH.to_owned(), index.write().into_bytes())];
        for (hash, bytes) in &self.pieces {
            files.push((piece_path(hash), bytes.clone()));
        }
        files
    }

    /// The pack as one file; see [`bundle`](crate::bundle).
    pub fn bundle(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut index = self.index.clone();
        for (hash, bytes) in &self.pieces {
            if let Some(piece) = index.pieces.get_mut(hash) {
                piece.offset = Some(out.len() as u64);
            }
            out.extend_from_slice(bytes);
        }
        let text = index.write();
        let index_offset = out.len() as u64;
        out.extend_from_slice(text.as_bytes());
        let trailer = Trailer {
            version: VERSION as u16,
            index_offset,
            index_len: text.len() as u64,
            pack_len: out.len() as u64 + TRAILER_LEN,
        };
        out.extend_from_slice(&trailer.to_bytes());
        out
    }
}
