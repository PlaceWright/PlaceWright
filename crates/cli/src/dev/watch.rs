//! Which files a game is made of, whether a change is to one of them, and when a burst of
//! changes is over.
//!
//! Folders are watched and never a file by itself: a program that saves by writing a new file
//! over the old one leaves a watched file behind, and its folder not.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use notify::event::{EventKind, ModifyKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};
use placewright_native::files;
use placewright_project::{Alone, Opened};

use super::say;

/// How long nothing more may change before the changes are taken to be over.
const QUIET: Duration = Duration::from_millis(100);

/// Folders that hold no part of a game, whatever changes in them.
const NEVER: [&str; 2] = [".git", files::OWN_FOLDER];

/// Folders a place played alone has things in beside what its tree is made of.
const ANIMATIONS: &str = "animations";

/// Something that changed on the disk.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Change {
    /// None where the system lost count of what did.
    pub path: Option<PathBuf>,
    /// Whether something came, went or has another name, and not its contents alone.
    pub shape: bool,
}

/// A path as it is compared: some systems take two spellings for one file.
fn key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.to_lowercase().replace('/', "\\")
    } else if cfg!(target_os = "macos") {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

/// What a game is made of.
#[derive(Clone, Default)]
pub(super) struct Known {
    /// Every file and folder that was read, and what was looked for and not there.
    paths: Vec<PathBuf>,
    keys: HashSet<String>,
    /// The folders those are in, all the way up.
    above: HashSet<String>,
    /// Folders of which everything counts.
    whole: Vec<PathBuf>,
    /// Whether the last reading failed, so that any change may be what puts it right.
    lost: bool,
}

impl Known {
    /// Of a place that was opened from what `from` names.
    pub fn of(alone: &Alone, opened: &Opened, from: &Path) -> Known {
        let absolute = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let mut paths: Vec<PathBuf> = opened.files.iter().cloned().collect();
        paths.push(absolute(from));
        paths.extend(alone.game.as_deref().map(absolute));
        paths.extend(alone.world.as_deref().map(absolute));
        let whole = vec![absolute(&alone.assets), alone.folder.join(ANIMATIONS)];
        Known::from(paths, whole)
    }

    fn from(paths: Vec<PathBuf>, whole: Vec<PathBuf>) -> Known {
        let above = paths.iter().chain(&whole);
        let above = above.flat_map(|path| path.ancestors().skip(1)).map(key);
        Known {
            keys: paths.iter().map(|path| key(path)).collect(),
            above: above.collect(),
            paths,
            whole,
            lost: false,
        }
    }

    /// Of a game of these places.
    pub fn of_all<'a>(places: impl Iterator<Item = &'a Known>) -> Known {
        let mut all = Known::default();
        for place in places {
            all.paths.extend(place.paths.iter().cloned());
            all.keys.extend(place.keys.iter().cloned());
            all.above.extend(place.above.iter().cloned());
            let whole = place.whole.iter().filter(|it| !all.whole.contains(it));
            let whole: Vec<PathBuf> = whole.cloned().collect();
            all.whole.extend(whole);
            all.lost |= place.lost;
        }
        all
    }

    /// Takes any change for one of the game's, until it is opened again.
    pub fn nothing_is_known(&mut self) {
        self.lost = true;
    }

    fn in_whole(&self, path: &Path) -> bool {
        self.whole.iter().any(|folder| path.starts_with(folder))
    }

    /// Whether a change may be to the game, which is then opened again to tell.
    pub fn may_be(&self, change: &Change) -> bool {
        let Some(path) = &change.path else {
            return true;
        };
        let is_never = |part: &std::ffi::OsStr| NEVER.iter().any(|name| part == *name);
        if path.iter().any(is_never) {
            return false;
        }
        // A folder is said to change with each thing in it, which has a change of its own.
        if !change.shape && path.is_dir() {
            return false;
        }
        let beside = || path.parent().is_some_and(|it| self.keys.contains(&key(it)));
        self.lost || self.is(path) || self.in_whole(path) || beside()
    }

    /// Whether a path is of something the game is made of, or of a folder that is in.
    fn is(&self, path: &Path) -> bool {
        let key = key(path);
        self.keys.contains(&key) || self.above.contains(&key)
    }

    /// Whether the game is another than it was before `changes`, now that it is `now`.
    pub fn differs(&self, now: &Known, changes: &[Change]) -> bool {
        let is = |path: &PathBuf| self.is(path) || now.is(path) || now.in_whole(path);
        let any = |change: &Change| change.path.as_ref().is_none_or(is);
        self.keys != now.keys || changes.iter().any(any)
    }

    /// The first of the changes that is to a file the game is made of.
    pub fn first_of<'a>(&self, changes: &'a [Change]) -> Option<&'a Path> {
        let mut paths = changes.iter().filter_map(|change| change.path.as_deref());
        paths.find(|path| self.is(path) || self.in_whole(path))
    }

    /// The folders to watch, and whether with all that is in them, for a game in `folder`.
    ///
    /// All of its folder is one watch on Windows and macOS. On Linux each folder in it would
    /// be one, `node_modules` and all, so only what was read is watched there.
    pub fn to_watch(&self, folder: &Path) -> BTreeMap<PathBuf, bool> {
        let all = !cfg!(target_os = "linux");
        folders(self.paths.iter().chain(&self.whole), folder, all)
    }
}

fn folders<'a>(
    paths: impl Iterator<Item = &'a PathBuf>,
    game: &Path,
    all: bool,
) -> BTreeMap<PathBuf, bool> {
    let mut watched: BTreeMap<PathBuf, bool> = BTreeMap::from([(game.to_owned(), all)]);
    for path in paths {
        if path.is_dir() {
            watched.insert(path.clone(), true);
        }
        // What is replaced, or not there yet, is seen from above it.
        if let Some(above) = path.ancestors().skip(1).find(|above| above.is_dir()) {
            watched.entry(above.to_owned()).or_insert(false);
        }
    }
    let covered: Vec<PathBuf> = watched
        .keys()
        .filter(|path| {
            let mut above = path.ancestors().skip(1);
            above.any(|above| watched.get(above) == Some(&true))
        })
        .cloned()
        .collect();
    for path in covered {
        watched.remove(&path);
    }
    watched
}

/// When a burst of changes is over.
#[derive(Default)]
pub(super) struct Settle {
    over: Option<Instant>,
}

impl Settle {
    pub fn changed(&mut self, now: Instant) {
        self.over = Some(now + QUIET);
    }

    /// There is something to do, and nothing to wait for.
    pub fn at_once(&mut self) {
        self.over = Some(Instant::now());
    }

    /// How long until it is over, if there is one.
    pub fn left(&self, now: Instant) -> Option<Duration> {
        self.over.map(|over| over.saturating_duration_since(now))
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.over.is_some_and(|over| over <= now)
    }

    pub fn done(&mut self) {
        self.over = None;
    }
}

/// Hears of changes in the folders it is told to follow.
pub(super) struct Watcher {
    watcher: RecommendedWatcher,
    followed: BTreeMap<PathBuf, bool>,
}

impl Watcher {
    /// `hears` is called from another thread.
    pub fn new(hears: impl Fn(Change) + Send + 'static) -> Result<Watcher, String> {
        let handler = move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else {
                return hears(Change {
                    path: None,
                    shape: true,
                });
            };
            if event.need_rescan() {
                hears(Change {
                    path: None,
                    shape: true,
                });
            }
            let shape = match event.kind {
                // Reading a file is no change to it.
                EventKind::Access(_) => return,
                EventKind::Modify(ModifyKind::Name(_)) => true,
                EventKind::Modify(_) => false,
                _ => true,
            };
            for path in event.paths {
                hears(Change {
                    path: Some(path),
                    shape,
                });
            }
        };
        let watcher = notify::recommended_watcher(handler)
            .map_err(|why| format!("the files cannot be watched: {why}"))?;
        Ok(Watcher {
            watcher,
            followed: BTreeMap::new(),
        })
    }

    /// Follows these folders, each with all in it or not, and no others.
    pub fn follow(&mut self, folders: BTreeMap<PathBuf, bool>) {
        let gone = self.followed.iter();
        let gone = gone.filter(|(path, all)| folders.get(*path) != Some(all) || !path.is_dir());
        let gone: Vec<PathBuf> = gone.map(|(path, _)| path.clone()).collect();
        for path in gone {
            // A folder that was removed took its watch with it.
            let _ = self.watcher.unwatch(&path);
            self.followed.remove(&path);
        }
        for (path, all) in folders {
            if self.followed.contains_key(&path) {
                continue;
            }
            let mode = match all {
                true => RecursiveMode::Recursive,
                false => RecursiveMode::NonRecursive,
            };
            match self.watcher.watch(&path, mode) {
                Ok(()) => {
                    self.followed.insert(path, all);
                }
                Err(why) => say(&format!(
                    "warning: what is saved in {} will not be seen: {why}",
                    path.display()
                )),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc;

    use super::*;

    fn change(path: &Path, shape: bool) -> Change {
        Change {
            path: Some(path.to_owned()),
            shape,
        }
    }

    /// An empty folder of one test's own.
    fn folder(name: &str) -> PathBuf {
        let name = format!("placewright-watch-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("src/shared")).unwrap();
        path
    }

    fn known(game: &Path, scripts: &[&str]) -> Known {
        let mut paths = vec![game.join("default.project.json"), game.join("src")];
        paths.extend(scripts.iter().map(|script| game.join("src").join(script)));
        Known::from(paths, vec![game.join("assets")])
    }

    #[test]
    fn only_what_the_game_is_made_of_has_it_opened_again() {
        let game = folder("only");
        let known = known(&game, &["a.luau", "shared"]);
        let is = |path: &str, shape| known.may_be(&change(&game.join(path), shape));
        assert!(is("src/a.luau", false));
        assert!(is("default.project.json", false));
        // New beside what was read, and in the assets.
        assert!(is("src/shared/new.luau", true));
        assert!(is("assets/images/1.png", false));
        // Gone with the folder it was in.
        assert!(is("src", true));
        // A folder that has only heard of a change in it.
        assert!(!is("src", false));
        assert!(!is("README.md", false));
        assert!(!is("node_modules/x/index.js", true));
        assert!(!is("src/.git/index", true));
        assert!(known.may_be(&Change {
            path: None,
            shape: true
        }));
        fs::remove_dir_all(game).unwrap();
    }

    #[test]
    fn a_file_beside_the_games_that_is_none_of_it_starts_nothing() {
        let game = folder("beside");
        let was = known(&game, &["a.luau"]);
        let same = known(&game, &["a.luau"]);
        let draft = change(&game.join("src/a.luau~"), true);
        assert!(was.may_be(&draft));
        assert!(!was.differs(&same, std::slice::from_ref(&draft)));
        assert!(was.differs(&same, &[draft, change(&game.join("src/a.luau"), false)]));
        let more = known(&game, &["a.luau", "b.luau"]);
        assert!(was.differs(&more, &[change(&game.join("src/b.luau"), true)]));
        fs::remove_dir_all(game).unwrap();
    }

    #[test]
    fn after_a_failure_any_change_may_put_it_right() {
        let game = folder("failure");
        let mut known = Known::default();
        let elsewhere = change(&game.join("other/file.json"), true);
        assert!(!known.may_be(&elsewhere));
        known.nothing_is_known();
        assert!(known.may_be(&elsewhere));
        assert!(!known.may_be(&change(&game.join(".git/index"), true)));
        fs::remove_dir_all(game).unwrap();
    }

    #[test]
    fn a_folder_is_watched_once() {
        let game = folder("once");
        let outside = folder("once-outside");
        let paths = [
            game.join("default.project.json"),
            game.join("src"),
            game.join("src/shared"),
            game.join("src/shared/a.luau"),
            outside.join("src"),
            game.join("gone/gone/a.json"),
        ];
        let all = folders(paths.iter(), &game, true);
        let wanted = [
            (game.clone(), true),
            (outside.clone(), false),
            (outside.join("src"), true),
        ];
        assert_eq!(all, BTreeMap::from(wanted));
        let some = folders(paths.iter(), &game, false);
        let wanted = [
            (game.clone(), false),
            (game.join("src"), true),
            (outside.clone(), false),
            (outside.join("src"), true),
        ];
        assert_eq!(some, BTreeMap::from(wanted));
        fs::remove_dir_all(game).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn a_burst_is_over_once_nothing_more_changes() {
        let start = Instant::now();
        let mut settle = Settle::default();
        assert!(!settle.is_over(start));
        settle.changed(start);
        settle.changed(start + QUIET / 2);
        assert!(!settle.is_over(start + QUIET));
        assert!(settle.is_over(start + QUIET / 2 + QUIET));
        settle.done();
        assert_eq!(settle.left(start), None);
    }

    /// As many editors save: a new file is written and given the old one's name.
    #[test]
    fn a_file_that_is_replaced_is_still_heard_of_the_second_time() {
        let game = folder("replaced");
        let file = game.join("src/a.luau");
        fs::write(&file, "1").unwrap();
        let (hears, heard) = mpsc::channel();
        let mut watcher = Watcher::new(move |change| {
            let _ = hears.send(change);
        })
        .unwrap();
        let known = known(&game, &["a.luau"]);
        watcher.follow(known.to_watch(&game));
        for text in ["2", "3"] {
            let beside = game.join("src/a.luau.tmp");
            fs::write(&beside, text).unwrap();
            fs::rename(&beside, &file).unwrap();
            let is_it = |change: Change| change.path.is_some_and(|it| key(&it) == key(&file));
            while !is_it(heard.recv_timeout(Duration::from_secs(30)).unwrap()) {}
            // What is left of this one is not taken for the next.
            while heard.recv_timeout(QUIET).is_ok() {}
        }
        drop(watcher);
        fs::remove_dir_all(game).unwrap();
    }
}
