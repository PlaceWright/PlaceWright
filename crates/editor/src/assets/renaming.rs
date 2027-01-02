//! Giving an asset another path along with all that names it. What would be changed is shown
//! first, and nothing else is done while it is.

use std::path::Path;
use std::rc::Rc;

use placewright_packager::naming::{Rename, Unfinished};

use super::helper::Wish;
use crate::output::Level;
use crate::state::{Question, State};

/// What is said while it is done.
const BUSY: &str = "Renaming\u{2026}";

impl State {
    /// Wants an asset given another path in the assets folder. What that changes is asked
    /// about first.
    pub fn rename_asset(&mut self, from: &str, to: &str) {
        let to = to.trim().trim_start_matches("asset://");
        // Who types a name with no ending means the one it has.
        let ending = from.rsplit_once('.').map(|(_, ending)| ending);
        let name = to.rsplit('/').next().unwrap_or(to);
        let to = match ending.filter(|_| !name.is_empty() && !name.contains('.')) {
            Some(ending) => format!("{to}.{ending}"),
            None => to.to_owned(),
        };
        if to == from {
            return;
        }
        if !self.save() {
            let words = "The asset is not renamed: not all that was changed is saved";
            self.output.say(Level::Error, words);
            return;
        }
        self.assets.busy = Some("Looking for what names it\u{2026}");
        self.assets.wish(Wish::Plan {
            from: from.to_owned(),
            to,
        });
    }

    pub(super) fn ask_to_rename(
        &mut self,
        from: &str,
        to: &str,
        plan: Result<Box<Rename>, String>,
    ) {
        self.assets.busy = None;
        let plan = match plan {
            Ok(plan) => plan,
            Err(why) => return self.tell_not_renamed(from, why),
        };
        let root = self.assets.game().and_then(Path::parent);
        let root = root.unwrap_or(Path::new("")).to_owned();
        let within = |path: &Path| {
            let path = path.strip_prefix(&root).unwrap_or(path);
            path.display().to_string().replace('\\', "/")
        };
        let moves = plan.moves.iter();
        let moves = moves.map(|(old, new)| format!("{} becomes {}", within(old), within(new)));
        let files = plan.edits.files.iter().map(|edit| {
            let times = match edit.turned {
                1 => "1 place".to_owned(),
                times => format!("{times} places"),
            };
            format!("{} names it in {times}", within(&edit.path))
        });
        let left = plan.edits.left.iter();
        let left = left.map(|left| format!("Stays, so look at it yourself: {left}"));
        let list = moves.chain(files).chain(left).collect();
        let count = plan.edits.files.len();
        let mut words = match count {
            0 => "No file of the project names it, so it alone is changed.".to_owned(),
            1 => "1 file that names it is changed with it.".to_owned(),
            count => format!("{count} files that name it are changed with it."),
        };
        let has_undo = self
            .document
            .as_ref()
            .is_some_and(|it| !it.history().is_empty());
        if count > 0 && has_undo {
            words.push_str(
                " The place is then read again, and what was done before cannot be undone.",
            );
        }
        let rename = move |state: &mut State| {
            state.assets.busy = Some(BUSY);
            state.assets.wish(Wish::Apply(plan.clone()));
        };
        self.question = Some(Question {
            heading: format!("Rename {from} to {to}?"),
            words,
            list,
            failed: None,
            answers: vec![("Rename".to_owned(), Rc::new(rename))],
        });
        self.assets.chosen = Some(from.to_owned());
        self.assets.renamed = Some(to.to_owned());
    }

    fn tell_not_renamed(&mut self, what: &str, why: String) {
        self.output.say(Level::Error, format!("not renamed: {why}"));
        self.question = Some(Question {
            heading: format!("{what} was not renamed"),
            words: why,
            list: Vec::new(),
            failed: None,
            answers: Vec::new(),
        });
    }

    /// Hears what came of a rename, and whether what the place is made from was changed.
    pub(super) fn hear_renamed(&mut self, done: Result<bool, String>) {
        self.assets.busy = None;
        let to = self.assets.renamed.take();
        match done {
            Ok(changed) => {
                self.assets.chosen = to;
                self.assets.reveal = true;
                self.output.say(Level::Plain, "renamed the asset");
                if changed {
                    self.read_again();
                }
            }
            Err(why) => {
                let what = self.assets.chosen.clone();
                self.tell_not_renamed(what.as_deref().unwrap_or("The asset"), why);
            }
        }
    }

    /// Asks once about a rename that was cut short, as where the computer went off.
    pub(super) fn ask_to_finish_rename(&mut self) {
        let is_free = self.question.is_none() && self.making.is_none() && !self.is_opening();
        if !is_free || self.assets.busy.is_some() || self.assets.asked == self.assets.unfinished {
            return;
        }
        let Some(rename) = self.assets.unfinished.clone() else {
            return;
        };
        self.assets.asked = Some(rename.clone());
        let Unfinished { renamed } = &rename;
        let list = renamed
            .iter()
            .map(|(from, to)| format!("{from} becomes {to}"));
        let list = list.collect();
        let finish = move |state: &mut State| {
            if !state.save() {
                let words = "Not finished: not all that was changed is saved";
                state.output.say(Level::Error, words);
                return;
            }
            state.assets.busy = Some(BUSY);
            state.assets.wish(Wish::Finish(rename.clone()));
        };
        self.question = Some(Question {
            heading: "A rename was cut short".to_owned(),
            words: "Some files name the asset by its new path, and some may by its old one. \
                    Until it is finished, the game may not find it."
                .to_owned(),
            list,
            failed: None,
            answers: vec![("Finish it".to_owned(), Rc::new(finish))],
        });
    }
}
