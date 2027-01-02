//! The files of a project, looked at on a thread until one is another.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, SystemTime};

/// How long after one look the next is.
const EVERY: Duration = Duration::from_millis(200);

/// How long nothing may change for what was written to be taken as done: a compiler writes
/// many files one after another.
const SETTLED: Duration = Duration::from_millis(60);

type Seen = BTreeMap<PathBuf, Option<(SystemTime, u64)>>;

pub(crate) struct Watch {
    files: Option<Sender<(BTreeSet<PathBuf>, SystemTime)>>,
    changed: Receiver<BTreeSet<PathBuf>>,
}

fn look(files: &BTreeSet<PathBuf>) -> Seen {
    let stamp = |file: &PathBuf| {
        let about = std::fs::metadata(file).ok()?;
        // The length of a folder says nothing.
        let length = if about.is_file() { about.len() } else { 0 };
        Some((about.modified().ok()?, length))
    };
    files
        .iter()
        .map(|file| (file.clone(), stamp(file)))
        .collect()
}

/// What was written after `since`, when the files began to be read. A time that is still to
/// come says nothing.
fn newer(seen: &Seen, since: SystemTime) -> BTreeSet<PathBuf> {
    let now = SystemTime::now();
    let is_newer = |stamp: &Option<(SystemTime, u64)>| {
        stamp.is_some_and(|(time, _)| time > since && time <= now)
    };
    let files = seen.iter().filter(|(_, stamp)| is_newer(stamp));
    files.map(|(file, _)| file.clone()).collect()
}

/// The files that both know and that are not the same in both.
fn differing(one: &Seen, other: &Seen) -> BTreeSet<PathBuf> {
    let differs = |(file, stamp): &(&PathBuf, _)| other.get(*file).is_some_and(|o| o != *stamp);
    let files = one.iter().filter(differs);
    files.map(|(file, _)| file.clone()).collect()
}

impl Watch {
    pub fn new() -> Watch {
        let (files, asked) = mpsc::channel::<(BTreeSet<PathBuf>, SystemTime)>();
        let (tell, changed) = mpsc::channel();
        let watch = move || {
            let mut files = BTreeSet::new();
            let mut seen = Seen::new();
            loop {
                let mut changed = BTreeSet::new();
                let mut now = match asked.recv_timeout(EVERY) {
                    Ok((others, since)) => {
                        files = others;
                        let now = look(&files);
                        changed = newer(&now, since);
                        now
                    }
                    Err(RecvTimeoutError::Timeout) => look(&files),
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                changed.append(&mut differing(&now, &seen));
                if changed.is_empty() {
                    seen = now;
                    continue;
                }
                loop {
                    std::thread::sleep(SETTLED);
                    let next = look(&files);
                    changed.append(&mut differing(&next, &now));
                    if next == now {
                        break;
                    }
                    now = next;
                }
                seen = now;
                if tell.send(changed).is_err() {
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new().name("watch".to_owned());
        let started = thread.spawn(watch).is_ok();
        Watch {
            files: started.then_some(files),
            changed,
        }
    }

    /// Looks at these from now on. What was read of them was read from `since` on.
    pub fn follow(&self, files: BTreeSet<PathBuf>, since: SystemTime) {
        if let Some(to) = &self.files {
            let _ = to.send((files, since));
        }
    }

    /// Those that changed since this was last asked.
    pub fn take_changed(&self) -> BTreeSet<PathBuf> {
        self.changed.try_iter().flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_written_while_it_was_read_is_heard_of() {
        let before = SystemTime::now() - Duration::from_secs(60);
        let after = SystemTime::now() + Duration::from_secs(60);
        let seen = |time| Seen::from([("a".into(), Some((time, 1)))]);
        let since = SystemTime::now() - Duration::from_secs(1);
        assert!(newer(&seen(before), since).is_empty());
        assert_eq!(newer(&seen(SystemTime::now()), since).len(), 1);
        assert!(newer(&seen(after), since).is_empty());
        assert_eq!(differing(&seen(before), &seen(since)).len(), 1);
        assert!(differing(&seen(before), &Seen::new()).is_empty());
    }
}
