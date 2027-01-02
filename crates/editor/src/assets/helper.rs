//! What reads the project's assets and what names them, on a thread of its own: a folder may
//! hold thousands of files, and a place take a second to read, while the window is drawn. It
//! also does what changes them, one thing after another, and looks by itself whether another
//! program did.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

use placewright_native::asset_lock;
use placewright_native::files::under;
use placewright_pack::{FileType, Kind};
use placewright_packager::assets::{self, Asset, AssetFile, Files, Seen, Status};
use placewright_packager::naming::{self, Rename, Unfinished};
use placewright_packager::{inspect_entry, project, PlaceReport, Project};
use placewright_upload::{items, Ids, Item, Lock, Sums, To};

use super::{Row, Sort};
use crate::making::folder_name;

/// How often the files are looked at for what others changed, at the most, and how many
/// times longer than the looking took it then rests.
const LOOKS_EVERY: Duration = Duration::from_secs(1);
const RESTS: u32 = 20;

/// Something the helper is asked to do. Each is answered by [`News::Done`] once it is done,
/// after what else there is to say of it.
pub enum Wish {
    /// From now on tell which assets there are and what uses them, or not, as while nobody
    /// looks at them.
    Look(bool),
    /// Copy these files into the assets folder.
    Add(Vec<PathBuf>),
    /// Work out what giving an asset another path comes to.
    Plan {
        from: String,
        to: String,
    },
    Apply(Box<Rename>),
    /// Do what is left of a rename that was cut short.
    Finish(Unfinished),
    /// From now on tell where each file stands with this owner on Roblox.
    Stands(Option<To>),
    /// Write a place out as a place file, with the ids its assets have with an owner.
    Export {
        place: PathBuf,
        to: Option<To>,
        file: PathBuf,
    },
}

pub enum News {
    /// The files were looked at: a count that is another once one of them is, and a rename
    /// that was cut short.
    Watched(u64, Option<Unfinished>),
    Looked(Box<Looked>),
    /// The path each file has now, or why it has none.
    Added(Vec<Result<String, String>>),
    Planned {
        from: String,
        to: String,
        plan: Result<Box<Rename>, String>,
    },
    /// A rename was done: whether it changed what places are made from.
    Renamed(Result<bool, String>),
    Exported(Result<Exported, String>),
    Done,
}

/// The assets as they are now.
#[derive(Default)]
pub struct Looked {
    pub rows: Vec<Row>,
    /// Whether what uses each is among it.
    pub with_uses: bool,
    /// The files the game names, or keeps all the same, by their paths.
    pub used: HashSet<String>,
    /// What is wrong with how files are named.
    pub notes: Vec<String>,
    /// Whom something was uploaded to.
    pub owners: Vec<To>,
    /// Where each file stands with the owner that was asked about.
    pub stands: Option<(To, Vec<Item>)>,
    /// Why they could not be looked at.
    pub failed: Option<String>,
}

/// A place that was written out.
pub struct Exported {
    pub file: PathBuf,
    /// How many paths became ids.
    pub turned: usize,
    /// The paths that stayed, each with where and why, and the files whose id is of what they
    /// held before.
    pub left: Vec<String>,
}

pub struct Helper {
    wishes: Sender<Wish>,
    news: Receiver<News>,
    /// How many wishes are not done.
    waiting: usize,
}

impl Helper {
    /// Starts it for a project, by its `placewright.toml`. It ends when this is dropped.
    pub fn start(game: PathBuf) -> Result<Helper, String> {
        let (wishes, asked) = mpsc::channel();
        let (say, news) = mpsc::channel();
        let work = move || {
            let mut looker = Looker::new(game);
            // A first look, and with each wish what comes of it.
            let mut rest = Duration::ZERO;
            loop {
                let wish = match asked.recv_timeout(rest) {
                    Ok(wish) => Some(wish),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                let began = Instant::now();
                let is_wish = wish.is_some();
                let looks = match wish {
                    Some(wish) => looker.grant(wish, &say),
                    None => false,
                };
                if looks || looker.is_changed() {
                    looker.look(&say);
                }
                if is_wish {
                    let _ = say.send(News::Done);
                }
                rest = LOOKS_EVERY.max(began.elapsed() * RESTS);
            }
        };
        std::thread::Builder::new()
            .name("assets".to_owned())
            .spawn(work)
            .map_err(|why| format!("the assets cannot be looked at: {why}"))?;
        Ok(Helper {
            wishes,
            news,
            waiting: 0,
        })
    }

    pub fn wish(&mut self, wish: Wish) {
        if self.wishes.send(wish).is_ok() {
            self.waiting += 1;
        }
    }

    pub fn waits(&self) -> bool {
        self.waiting > 0
    }

    pub fn poll(&mut self) -> Vec<News> {
        let all: Vec<News> = self.news.try_iter().collect();
        let done = all.iter().filter(|news| matches!(news, News::Done)).count();
        self.waiting = self.waiting.saturating_sub(done);
        all
    }
}

/// A file as it was when it was looked at.
type Stamp = (PathBuf, u64, Option<SystemTime>);

fn stamp(path: PathBuf) -> Stamp {
    let about = std::fs::metadata(&path).ok();
    let size = about.as_ref().map_or(0, std::fs::Metadata::len);
    let time = about.and_then(|about| about.modified().ok());
    (path, size, time)
}

struct Looker {
    game: PathBuf,
    /// Whether the assets are told of, and not only watched.
    looks: bool,
    to: Option<To>,
    seen: Seen,
    sums: Sums,
    /// Each place as it was last read, with its files then.
    reports: HashMap<PathBuf, (Vec<Stamp>, PlaceReport)>,
    /// The files of the assets folder at the last look, and the project's own two.
    folder: Option<Vec<Stamp>>,
    own: Vec<Stamp>,
    content: u64,
}

impl Looker {
    fn new(game: PathBuf) -> Looker {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        Looker {
            game,
            looks: false,
            to: None,
            seen: Seen::reading_at_once((threads / 2).clamp(1, 8)),
            sums: Sums::default(),
            reports: HashMap::new(),
            folder: None,
            own: Vec::new(),
            content: 0,
        }
    }

    fn project(&self) -> Result<Project, String> {
        project::read_unfinished(&self.game).map_err(|why| why.to_string())
    }

    /// Does what was asked. Returns whether the assets are to be looked at again.
    fn grant(&mut self, wish: Wish, say: &Sender<News>) -> bool {
        let news = match wish {
            Wish::Look(looks) => {
                let more = looks && !self.looks;
                self.looks = looks;
                return more;
            }
            Wish::Stands(to) => {
                self.to = to;
                return true;
            }
            Wish::Add(files) => News::Added(match self.project() {
                Ok(project) => {
                    let folder = project.assets_folder();
                    files
                        .iter()
                        .map(|file| assets::add(&folder, file))
                        .collect()
                }
                Err(why) => vec![Err(why)],
            }),
            Wish::Plan { from, to } => {
                let plan = self
                    .project()
                    .and_then(|it| naming::rename(&it, &from, &to));
                let plan = plan.map(Box::new);
                News::Planned { from, to, plan }
            }
            Wish::Apply(plan) => News::Renamed(plan.apply().map(|()| !plan.edits.files.is_empty())),
            Wish::Finish(rename) => {
                let done = self.project().and_then(|project| rename.finish(&project));
                News::Renamed(done.map(|()| true))
            }
            Wish::Export { place, to, file } => News::Exported(self.export(&place, to, file)),
        };
        // What was done is seen in the folder before it is heard of.
        let changes = !matches!(news, News::Planned { .. } | News::Exported(_));
        if changes {
            self.look(say);
        }
        let _ = say.send(news);
        false
    }

    fn of_folder(&self, project: &Project) -> Vec<Stamp> {
        let all = under(&project.assets_folder()).into_iter();
        let mut all: Vec<Stamp> = all.map(|(_, path)| stamp(path)).collect();
        all.sort();
        all
    }

    fn of_own(&self) -> Vec<Stamp> {
        let all = [self.game.clone(), asset_lock::beside(&self.game)];
        all.map(stamp).into()
    }

    /// Whether anything is another than at the last look.
    fn is_changed(&self) -> bool {
        let Ok(project) = self.project() else {
            return self.own != self.of_own();
        };
        let is_old = |(was, _): &(Vec<Stamp>, PlaceReport)| {
            was.iter().any(|one| stamp(one.0.clone()) != *one)
        };
        self.own != self.of_own()
            || self.folder.as_ref() != Some(&self.of_folder(&project))
            || (self.looks && self.reports.values().any(is_old))
    }

    fn look(&mut self, say: &Sender<News>) {
        self.own = self.of_own();
        let project = self.project();
        if let Ok(project) = &project {
            let folder = self.of_folder(project);
            if self.folder.as_ref().is_some_and(|was| *was != folder) {
                self.content += 1;
            }
            self.folder = Some(folder);
            let _ = say.send(News::Watched(self.content, naming::unfinished(project)));
        }
        if !self.looks {
            return;
        }
        let looked = project.and_then(|project| {
            if self.reports.is_empty() {
                // The files are there at once, and what uses them a while later.
                let first = self.look_with(&project, None)?;
                let _ = say.send(News::Looked(Box::new(first)));
            }
            let places = self.read_places(&project)?;
            self.look_with(&project, Some(&places))
        });
        let looked = looked.unwrap_or_else(|why| Looked {
            failed: Some(why),
            ..Looked::default()
        });
        let _ = say.send(News::Looked(Box::new(looked)));
    }

    /// Reads the places whose files are others than when they were last read.
    fn read_places(&mut self, project: &Project) -> Result<Vec<PlaceReport>, String> {
        let mut all = Vec::new();
        let mut was = std::mem::take(&mut self.reports);
        for entry in &project.places {
            let path = project.place_path(entry);
            let is_same = |(was, _): &(Vec<Stamp>, PlaceReport)| {
                was.iter().all(|one| stamp(one.0.clone()) == *one)
            };
            let read = match was.remove(&path).filter(is_same) {
                Some(read) => read,
                None => {
                    // Before it is read, so that a change meanwhile is seen the next time.
                    let began = SystemTime::now();
                    let report = inspect_entry(project, entry)?.1;
                    let files = report.files.iter().cloned().map(stamp);
                    let files = files.map(|(path, size, time)| {
                        let later = time.is_some_and(|time| time > began);
                        (path, size, time.filter(|_| !later))
                    });
                    (files.collect(), report)
                }
            };
            all.push(read.1.clone());
            self.reports.insert(path, read);
        }
        Ok(all)
    }

    fn look_with(
        &mut self,
        project: &Project,
        places: Option<&[PlaceReport]>,
    ) -> Result<Looked, String> {
        let reports = places.unwrap_or_default();
        let (list, files) = assets::of_project(project, reports, &mut self.seen)?;
        let lock = Lock::read(&asset_lock::beside(&project.path))?;
        let owners: Vec<To> = lock.owners().into_iter().collect();
        // Who never uploads has no file read for that.
        let to = self.to.or(match owners[..] {
            [only] => Some(only),
            _ => None,
        });
        let stands = to.map(|to| (to, items(&files, &lock, to, &mut self.sums)));
        let folder = project.assets_folder();
        let mut rows: Vec<Row> = list
            .iter()
            .filter_map(|asset| row(asset, &folder))
            .collect();
        rows.extend(files.unnamed.iter().map(|name| Row {
            name: name.clone(),
            reference: String::new(),
            file: Some(stamp(folder.join(name))),
            path: None,
            sort: Sort::Other,
            about: "file".to_owned(),
            uses: Vec::new(),
            added: false,
            note: Some("it is not a file an asset can be".to_owned()),
        }));
        rows.sort_by_cached_key(|row| (row.file.is_none(), row.name.to_lowercase()));
        let used = rows.iter().filter(|row| !row.is_unused());
        Ok(Looked {
            used: used.filter_map(|row| row.path.clone()).collect(),
            rows,
            with_uses: places.is_some(),
            notes: files.notes(),
            owners,
            stands,
            failed: None,
        })
    }

    fn export(&mut self, place: &Path, to: Option<To>, file: PathBuf) -> Result<Exported, String> {
        let project = self.project()?;
        let alone = placewright_project::alone(place);
        let whole = |path: &Path| path.canonicalize().ok();
        let is_read = |path: &Path| whole(path).is_some() && whole(path) == whole(&file);
        if is_read(&alone.place) || alone.world.as_deref().is_some_and(is_read) {
            let name = folder_name(&file);
            return Err(format!(
                "{name} is what the place is read from, and would be written over. Give another \
                 name"
            ));
        }
        let classes = placewright_classdata::class_db();
        let mut tree = alone.read(&classes).map_err(|why| why.to_string())?;
        let files = Files::of(&project, &mut self.seen)?;
        let lock = Lock::read(&asset_lock::beside(&project.path))?;
        let ids = Ids::of(&files, &lock, to, &mut self.sums);
        let (turned, left) = naming::in_tree(&mut tree, &|at, form| ids.turn(at, form));
        tree.write_place(&classes, &file)
            .map_err(|why| why.to_string())?;
        let older = ids.older().into_iter();
        let older =
            older.map(|(file, state)| format!("{file} has the id of what it held: {state}"));
        let left = left.iter().map(ToString::to_string).chain(older);
        let left = left
            .chain(tree.warnings.iter().map(ToString::to_string))
            .collect();
        Ok(Exported { file, turned, left })
    }
}

/// What the panel has of an asset. `None` for one that the engine has an original of or needs
/// nothing for, and for a number that may be no asset at all.
fn row(asset: &Asset, folder: &Path) -> Option<Row> {
    let (file, note) = match &asset.status {
        Status::Ours(_) | Status::SetAside(_) | Status::Skipped => return None,
        Status::Missing if asset.is_possible() => return None,
        Status::Missing => (None, Some("the project has no file for it".to_owned())),
        Status::NoFile(why) => (None, Some(why.clone())),
        Status::Clash(names) => {
            let words = format!("it has several files, {}. Keep one", names.join(", "));
            (None, Some(words))
        }
        Status::Supplied(file) => (Some(&**file), asset.packed().and_then(Result::err)),
    };
    let within = file.and_then(|file| file.path.strip_prefix(folder).ok());
    let within = within.map(|path| path.to_string_lossy().replace('\\', "/"));
    let reference = asset.key.to_string();
    let sort = match file {
        Some(file) => sort_of(asset, file),
        None => asset
            .kinds
            .first()
            .map_or(Sort::Other, |kind| Sort::of(*kind)),
    };
    Some(Row {
        name: within.unwrap_or_else(|| reference.clone()),
        path: asset.path().filter(|_| file.is_some()).map(str::to_owned),
        reference,
        sort,
        about: file.map_or_else(|| asset.kinds_text(), |file| file.file_type.to_string()),
        file: file.map(|file| stamp(file.path.clone())),
        uses: asset.uses.iter().map(ToString::to_string).collect(),
        added: asset.added,
        note,
    })
}

fn sort_of(asset: &Asset, file: &AssetFile) -> Sort {
    match asset.packed() {
        Some(Ok(Kind::Image)) => return Sort::Image,
        Some(Ok(Kind::Sound)) => return Sort::Sound,
        Some(Ok(Kind::Mesh)) => return Sort::Mesh,
        Some(Ok(Kind::Animation)) => return Sort::Animation,
        Some(Ok(Kind::Video)) => return Sort::Video,
        Some(Ok(Kind::Font)) => return Sort::Font,
        Some(Ok(Kind::Model)) => return Sort::Model,
        _ => {}
    }
    match file.file_type {
        FileType::Mesh | FileType::Fbx | FileType::Gltf => Sort::Mesh,
        FileType::Video | FileType::Mp4 | FileType::OtherVideo => Sort::Video,
        FileType::Model => Sort::Model,
        _ => match file.file_type.packed_as() {
            Ok(Kind::Image) => Sort::Image,
            Ok(Kind::Sound) => Sort::Sound,
            Ok(Kind::Font) => Sort::Font,
            _ => Sort::Other,
        },
    }
}
