//! What a player and a server would else make of a game's images and meshes each time they
//! load, made once and put in the packs beside them: images in the blocks a graphics card
//! reads, meshes with their lesser levels of detail, and the hulls meshes collide as. Its
//! sounds are written again smaller, where the project asks for that.
//!
//! Each is made by the function that makes it as it loads. A form that cannot be made, or
//! that a reader finds no use in, is left out: what asks for it is then given the file.
//!
//! The results are kept in a folder of the project's outputs, so that the next build makes
//! only those of files that are new.

mod blocks;
mod sound;
mod wants;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use placewright_mesh::Fewer;
use placewright_pack::ids::{Form, GAME_ICON};
use placewright_pack::image::Effort;
use placewright_pack::{Encoding, Hash, Kind, PackBuilder, Stored};
use placewright_physics::{write_cuts, Fit};
use placewright_render::{Family, ModelMesh};

use crate::project::{Compress, Compression};
use crate::room::{self, Room};
pub use wants::{Want, Wants};

/// The folder in a project's outputs that keeps what was made.
pub const FOLDER: &str = "baked";

/// Raised when what is made of the same file changes, so that nothing an older build kept
/// is taken for it.
const MADE_AS: u32 = 5;

/// How many of each were made for the packs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Baked {
    pub images: usize,
    pub meshes: usize,
    pub hulls: usize,
    /// The sounds written again smaller.
    pub sounds: usize,
}

/// Each image of a pack in the blocks a phone reads, by the id it is held under in those of
/// a computer, or `None` for one that is not packed for a phone.
pub type ForPhones = BTreeMap<String, Option<Stored>>;

/// One thing to make: of which asset, as what, and what for.
struct Work<'a> {
    id: String,
    kind: Kind,
    bytes: &'a [u8],
    wants: BTreeSet<Want>,
    /// The blocks an image is packed in.
    family: Family,
    /// How much smaller it is made; hulls are made the same whatever this is.
    compression: Compression,
}

/// Makes what the images and meshes of `builder` are wanted as, and adds it to them. What
/// `kept` holds of an earlier build is taken from there, and what is made is put there.
/// Images and meshes are made as small as `compress` says. With `phones` each image is made
/// for those too, which is given back and not added.
pub fn add(
    builder: &mut PackBuilder,
    wants: &Wants,
    compress: Compress,
    phones: bool,
    kept: Option<&Path>,
    told: &mut dyn FnMut(usize, usize),
) -> (Baked, ForPhones) {
    let mut work = Vec::new();
    for (names, bytes) in builder.named(Kind::Image) {
        // The window's icon is read by the player itself.
        if names[0] == GAME_ICON {
            continue;
        }
        for family in [Family::Bc, Family::Astc] {
            if family == Family::Bc || phones {
                work.push(Work {
                    id: Form::Drawn.of(names[0]),
                    kind: Kind::Texture,
                    bytes,
                    wants: wants.of_image(&names),
                    family,
                    compression: compress.images,
                });
            }
        }
    }
    for (names, bytes) in builder.named(Kind::Mesh) {
        for (form, kind) in [(Form::Drawn, Kind::DrawnMesh), (Form::Hulls, Kind::Hulls)] {
            work.push(Work {
                id: form.of(names[0]),
                kind,
                bytes,
                family: Family::Bc,
                wants: match form {
                    Form::Drawn => BTreeSet::new(),
                    Form::Hulls => wants.of_mesh(&names),
                },
                compression: match form {
                    Form::Drawn => compress.meshes,
                    Form::Hulls => Compression::None,
                },
            });
        }
    }
    for (names, bytes) in builder.named(Kind::Sound) {
        if compress.sound != Compression::None {
            work.push(Work {
                id: names[0].to_owned(),
                kind: Kind::Sound,
                bytes,
                wants: wants.of_sound(&names),
                family: Family::Bc,
                compression: compress.sound,
            });
        }
    }
    let kept = kept.filter(|folder| std::fs::create_dir_all(folder).is_ok());
    let room = Room::new(room::MOST);
    let made = on_threads(&work, &|work| made_or_kept(work, kept, &room), told);
    if let Some(folder) = kept {
        let used = made.iter().map(|(name, _)| name.as_str()).collect();
        forget_others(folder, &used);
    }
    let ids: Vec<_> = (work.into_iter())
        .map(|work| (work.id, work.kind, work.family))
        .collect();
    let (mut baked, mut for_phones) = (Baked::default(), ForPhones::new());
    for ((id, kind, family), (_, piece)) in ids.into_iter().zip(made) {
        if family == Family::Astc {
            for_phones.insert(id, piece);
            continue;
        }
        let Some(piece) = piece else {
            continue;
        };
        match kind {
            Kind::Texture => baked.images += 1,
            Kind::DrawnMesh => baked.meshes += 1,
            Kind::Sound => {
                // In place of its file, and as a file: its length is still to be read.
                baked.sounds += 1;
                let bytes = match piece.encoding {
                    Encoding::None => Some(std::sync::Arc::unwrap_or_clone(piece.bytes)),
                    Encoding::Deflate => miniz_oxide::inflate::decompress_to_vec(&piece.bytes).ok(),
                };
                if let Some(bytes) = bytes {
                    builder.add(&id, kind, bytes);
                }
                continue;
            }
            _ => baked.hulls += 1,
        }
        builder.add_stored(&id, kind, piece);
    }
    (baked, for_phones)
}

/// Does each piece of work on as many threads as the machine runs at once, and gives the
/// results in the work's order. `told` is given how many are done, of how many, as each is.
fn on_threads<W: Sync, R: Send>(
    work: &[W],
    of: &(dyn Fn(&W) -> R + Sync),
    told: &mut dyn FnMut(usize, usize),
) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let (one_done, each_done) = std::sync::mpsc::channel();
        let run = |one_done: std::sync::mpsc::Sender<()>| {
            let mut done = Vec::new();
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(one) = work.get(at) else {
                    return done;
                };
                done.push((at, of(one)));
                let _ = one_done.send(());
            }
        };
        let threads: Vec<_> = (0..threads.min(work.len()))
            .map(|_| {
                let one_done = one_done.clone();
                scope.spawn(move || run(one_done))
            })
            .collect();
        // Ends when every thread has, each of which holds a sender until then.
        drop(one_done);
        for (n, ()) in each_done.iter().enumerate() {
            told(n + 1, work.len());
        }
        let joined = threads.into_iter().map(|thread| match thread.join() {
            Ok(done) => done,
            Err(panicked) => std::panic::resume_unwind(panicked),
        });
        joined.flatten().collect()
    });
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

/// What an earlier build kept of this, or what is made now and kept, with the name of the
/// file it is kept in. Making one waits for its part of `room`.
fn made_or_kept(work: &Work<'_>, folder: Option<&Path>, room: &Room) -> (String, Option<Stored>) {
    let how = work.compression.text();
    let blocks = match work.family {
        Family::Bc => "",
        Family::Astc => "astc ",
    };
    let said = format!(
        "{MADE_AS} {} {:?} {how} {blocks}",
        work.kind.name(),
        work.wants
    );
    let name = Hash::of(format!("{said}{}", Hash::of(work.bytes)).as_bytes()).to_string();
    let path = folder.map(|folder| folder.join(&name));
    if let Some(piece) = path.as_deref().and_then(read_kept) {
        return (name, piece);
    }
    let _part = room.take(room::needed(work.bytes, work.bytes.len() as u64));
    let made = make(work);
    let piece = made.map(|bytes| Stored::new(&bytes, work.kind, Effort::Small));
    if let Some(path) = path {
        // One that cannot be kept is made again by the next build.
        let _ = keep(&path, piece.as_ref());
    }
    (name, piece)
}

/// Makes one form of a file. `None` where it has none.
fn make(work: &Work<'_>) -> Option<Vec<u8>> {
    let (bytes, wants, compression) = (work.bytes, &work.wants, work.compression);
    match work.kind {
        Kind::Texture => blocks::texture(bytes, wants, work.family, compression),
        Kind::Sound => sound::smaller(bytes, wants, compression),
        Kind::DrawnMesh => {
            let mesh = placewright_mesh::read(bytes).ok()?;
            ModelMesh::with_levels(mesh).write_in(fewer(compression))
        }
        Kind::Hulls => {
            let fits = wants.iter().filter_map(|want| match want {
                Want::Fit(fit) => Some(*fit),
                _ => None,
            });
            // Every mesh has these two, which are small: a script may ask for either.
            let fits: BTreeSet<Fit> = fits.chain([Fit::Box, Fit::Hull]).collect();
            let cuts = placewright_simulation::cut_mesh(bytes, fits).ok()?;
            Some(write_cuts(&cuts))
        }
        _ => None,
    }
}

/// In how many bits a mesh's corners are written at each level: 16 for each axis of a
/// place tell apart a hundredth of a stud across a mesh 600 studs wide, 14 across one of
/// 160, and 12 across one of 40.
fn fewer(compression: Compression) -> Option<Fewer> {
    let (place, way) = match compression {
        Compression::None => return None,
        Compression::Minimal => (16, 12),
        Compression::Medium => (14, 8),
        Compression::High => (12, 8),
    };
    Some(Fewer { place, way })
}

/// A kept piece as a file: how it is stored, its size once decoded, and its bytes; or an
/// empty file for one that has none.
fn keep(path: &Path, piece: Option<&Stored>) -> std::io::Result<()> {
    let mut out = Vec::new();
    if let Some(piece) = piece {
        out.push(match piece.encoding {
            Encoding::None => 0,
            Encoding::Deflate => 1,
        });
        out.extend(piece.size.to_le_bytes());
        out.extend(Hash::of(&piece.bytes).to_string().as_bytes());
        out.extend(piece.bytes.iter());
    }
    // Named whole at once, so a build that is stopped leaves no half of one.
    let part = path.with_extension("part");
    std::fs::write(&part, out)?;
    std::fs::rename(part, path)
}

/// Reads what [`keep`] wrote. `None` for a file that is not there or is damaged.
fn read_kept(path: &Path) -> Option<Option<Stored>> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() {
        return Some(None);
    }
    let ([encoding], rest) = bytes.split_first_chunk()?;
    let (size, rest) = rest.split_first_chunk()?;
    let (hash, rest) = rest.split_first_chunk::<64>()?;
    let encoding = match encoding {
        0 => Encoding::None,
        1 => Encoding::Deflate,
        _ => return None,
    };
    if Hash::of(rest).to_string().as_bytes() != hash {
        return None;
    }
    Some(Some(Stored {
        bytes: rest.to_vec().into(),
        encoding,
        size: u64::from_le_bytes(*size),
    }))
}

/// Removes what no file of the project comes to any more.
fn forget_others(folder: &Path, used: &BTreeSet<&str>) {
    let found = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let others = found
        .map(|file| file.path())
        .filter(|path| !(path.file_name()).is_some_and(|n| used.contains(&*n.to_string_lossy())));
    for path in others.filter(|path| is_ours(path)) {
        let _ = std::fs::remove_file(path);
    }
}

/// Whether a file is named as this names one.
fn is_ours(path: &Path) -> bool {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    path.is_file() && Hash::from_hex(&stem).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_physics::read_cuts;
    use placewright_testkit::meshes::trough;
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;

    #[test]
    fn work_under_way_stays_within_its_room_and_one_larger_than_that_is_done_alone() {
        const MOST: u64 = 100;
        let sizes: Vec<u64> = (0..200).map(|n| [1, 30, 7, 55, 250][n % 5]).collect();
        let room = Room::new(MOST);
        let now = AtomicU64::new(0);
        let mut told = Vec::new();
        let done = on_threads(
            &sizes,
            &|&size| {
                let _part = room.take(size);
                let with = now.fetch_add(size, Ordering::SeqCst) + size;
                assert!(with <= MOST || with == size, "{with} with one of {size}");
                std::thread::sleep(Duration::from_micros(200));
                now.fetch_sub(size, Ordering::SeqCst);
                size
            },
            &mut |n, of| told.push((n, of)),
        );
        assert_eq!(done, sizes);
        assert_eq!(told, (1..=200).map(|n| (n, 200)).collect::<Vec<_>>());
    }

    #[test]
    fn a_panic_gives_its_room_back_and_is_the_callers() {
        let room = Room::new(10);
        let did = AtomicUsize::new(0);
        let work: Vec<usize> = (0..50).collect();
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            on_threads(
                &work,
                &|&n| {
                    let _part = room.take(10);
                    assert_ne!(n, 0, "the first is bad");
                    did.fetch_add(1, Ordering::SeqCst);
                },
                &mut |_, _| {},
            )
        }));
        let why = ran.unwrap_err();
        let why = why.downcast_ref::<String>().unwrap();
        assert!(why.contains("the first is bad"), "{why}");
        // The threads that are left do the rest, where there are any.
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        assert!(threads == 1 || did.into_inner() == 49);
    }

    #[test]
    fn what_is_baked_is_what_is_made_as_a_game_loads_and_is_kept_for_the_next_build() {
        let folder = std::env::temp_dir().join(format!("placewright-baked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut builder = PackBuilder::new();
        builder.add("placewright://m", Kind::Mesh, trough());
        builder.alias("rbxassetid://1", "placewright://m");
        builder.add("placewright://bad", Kind::Mesh, vec![1, 2, 3]);
        let mut wants = Wants::default();
        wants.note("rbxassetid://1", Want::Fit(Fit::Cut));
        let bake = |wants: &Wants| {
            let mut builder = builder.clone();
            let (baked, _) = add(
                &mut builder,
                wants,
                Compress::all(Compression::None),
                false,
                Some(&folder),
                &mut |_, _| {},
            );
            assert_eq!((baked.meshes, baked.hulls), (1, 1));
            let pack = builder.build("b", placewright_pack::Sides::BOTH).unwrap();
            let piece = |form: Form| {
                let asset = &pack.index.assets[&form.of("placewright://m")];
                let piece = &pack.index.pieces[&asset.piece];
                let stored = &pack.pieces[&asset.piece];
                match piece.encoding {
                    Encoding::None => stored.to_vec(),
                    Encoding::Deflate => miniz_oxide::inflate::decompress_to_vec(stored).unwrap(),
                }
            };
            (piece(Form::Drawn), piece(Form::Hulls))
        };
        let (drawn, hulls) = bake(&wants);
        let mesh = placewright_mesh::read(&trough()).unwrap();
        assert_eq!(Some(&drawn), ModelMesh::with_levels(mesh).write().as_ref());
        let fits = [Fit::Box, Fit::Hull, Fit::Cut];
        let cut = placewright_simulation::cut_mesh(&trough(), fits).unwrap();
        assert_eq!(read_cuts(&hulls), Some(cut));
        // The next build takes them from the folder, and what is damaged there it makes.
        let kept = || {
            std::fs::read_dir(&folder)
                .unwrap()
                .map(|f| f.unwrap().path())
        };
        assert_eq!(kept().count(), 4);
        for path in kept() {
            let mut bytes = std::fs::read(&path).unwrap();
            if let Some(last) = bytes.last_mut() {
                *last ^= 1;
                std::fs::write(path, bytes).unwrap();
            }
        }
        assert_eq!(bake(&wants), (drawn.clone(), hulls));
        // One of other wants is another, and the last build's own is let go of.
        let (same, fewer) = bake(&Wants::default());
        assert_eq!(same, drawn);
        assert_eq!(read_cuts(&fewer).unwrap().len(), 2);
        assert_eq!(kept().count(), 4);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_sound_made_smaller_takes_its_files_place_and_a_mesh_is_kept_in_fewer_bits() {
        let folder = std::env::temp_dir().join(format!("placewright-less-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let file = sound::tests::wav(44_100, 2.0);
        let mut builder = PackBuilder::new();
        builder.add("placewright://s", Kind::Sound, file.clone());
        builder.alias("rbxassetid://2", "placewright://s");
        builder.add("placewright://m", Kind::Mesh, trough());
        let bake = |compress: Compress| {
            let mut builder = builder.clone();
            let (baked, _) = add(
                &mut builder,
                &Wants::default(),
                compress,
                false,
                Some(&folder),
                &mut |_, _| {},
            );
            let sounds: Vec<Vec<u8>> = (builder.named(Kind::Sound))
                .map(|(names, bytes)| {
                    assert_eq!(names, ["placewright://s", "rbxassetid://2"]);
                    bytes.to_vec()
                })
                .collect();
            let pack = builder.build("b", placewright_pack::Sides::BOTH).unwrap();
            let asset = &pack.index.assets[&Form::Drawn.of("placewright://m")];
            let stored = &pack.pieces[&asset.piece];
            let drawn = match pack.index.pieces[&asset.piece].encoding {
                Encoding::None => stored.to_vec(),
                Encoding::Deflate => miniz_oxide::inflate::decompress_to_vec(stored).unwrap(),
            };
            (baked.sounds, sounds, drawn, stored.len())
        };
        // With none the sound is its file, and the mesh as it is made when a game loads.
        let (count, sounds, whole, stored_whole) = bake(Compress::all(Compression::None));
        assert_eq!((count, &sounds), (0, &vec![file.clone()]));
        let mesh = placewright_mesh::read(&trough()).unwrap();
        assert_eq!(Some(&whole), ModelMesh::with_levels(mesh).write().as_ref());
        // With more, the sound is an Ogg file as long, still a file whose length is read,
        // and the mesh is the same triangles in fewer bytes.
        let high = Compress::all(Compression::High);
        let (count, sounds, fewer, stored_fewer) = bake(high);
        assert_eq!(count, 1);
        assert!(sounds[0].starts_with(b"OggS") && sounds[0].len() < file.len() / 4);
        let seconds = placewright_sound::seconds(&sounds[0]).unwrap();
        assert!((seconds - 2.0).abs() < 0.01, "{seconds}");
        assert!(fewer.len() < whole.len() && stored_fewer <= stored_whole);
        let (whole, fewer) = (
            ModelMesh::read(&whole).unwrap(),
            ModelMesh::read(&fewer).unwrap(),
        );
        assert_eq!(
            placewright_mesh::read(&fewer.write().unwrap())
                .unwrap()
                .triangles
                .len(),
            {
                placewright_mesh::read(&whole.write().unwrap())
                    .unwrap()
                    .triangles
                    .len()
            }
        );
        // What collides as the mesh can be cut from what is ready to draw alone.
        let ready = fewer.write_in(super::fewer(Compression::High)).unwrap();
        assert!(placewright_simulation::cut_mesh(&ready, [Fit::Hull]).is_ok());
        // The next build takes both from the folder.
        assert_eq!(bake(high).1, sounds);
        // Each kind goes by its own level.
        let sound_alone = Compress {
            sound: Compression::High,
            ..Compress::all(Compression::None)
        };
        let (count, again, drawn, _) = bake(sound_alone);
        assert_eq!((count, &again), (1, &sounds));
        assert_eq!(Some(drawn), whole.write());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
