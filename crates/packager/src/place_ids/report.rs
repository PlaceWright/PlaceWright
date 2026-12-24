//! What is worked out for a project's places, set beside the ids the project gives.

use std::fmt::Write as _;

use super::{solve, Confidence, Facts, PlaceGuess, Solution};
use crate::project::{PlaceEntry, Project, NO_ID};
use crate::report::PlaceReport;

/// Works out the ids of a project's places from their reports, in the project's order.
/// `settled` holds, for each place, the id not to doubt, if there is one: with none, the
/// answer is what the scripts alone say.
pub fn of_project(project: &Project, reports: &[PlaceReport], settled: &[Option<u64>]) -> Solution {
    let places: Vec<_> = project.places.iter().zip(reports).collect();
    let files: Vec<String> = places.iter().map(|(entry, _)| stem(entry)).collect();
    let contents: Vec<Vec<String>> = places
        .iter()
        .map(|(_, report)| {
            let held = report.services.iter().flat_map(|(_, under)| under);
            // Each is `Name (Class)`.
            let names = held.filter_map(|name| Some(name.rsplit_once(" (")?.0.to_owned()));
            names.collect()
        })
        .collect();
    let facts: Vec<Facts<'_>> = places
        .iter()
        .enumerate()
        .map(|(n, (entry, report))| Facts {
            file: &files[n],
            start: entry.start,
            contents: &contents[n],
            evidence: &report.place_ids,
            settled: settled.get(n).copied().flatten(),
        })
        .collect();
    solve(&facts)
}

fn stem(entry: &PlaceEntry) -> String {
    let stem = entry.file.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

/// Whether the scripts say another id than the one a place is given.
pub fn differs(given: u64, guess: &PlaceGuess) -> bool {
    guess
        .id
        .is_some_and(|(id, sure)| sure != Confidence::Any && id != given)
}

/// The teleports whose place cannot be told, each with the place it is in when there are
/// several.
pub fn untold(project: &Project, reports: &[PlaceReport]) -> Vec<String> {
    let several = project.places.len() > 1;
    let mut all = Vec::new();
    for (entry, report) in project.places.iter().zip(reports) {
        for one in &report.place_ids.untold {
            all.push(match several {
                true => format!("{}: {one}", stem(entry)),
                false => one.to_string(),
            });
        }
    }
    all
}

/// The ids of a project's places as `check` prints them: what each is given and what the
/// scripts say, and what the developer has to see to.
pub fn report(project: &Project, reports: &[PlaceReport]) -> String {
    let solution = of_project(project, reports, &[]);
    let mut text = String::new();
    if project.places.len() < 2 {
        if solution.left_over.is_empty() && untold(project, reports).is_empty() {
            return text;
        }
        let _ = writeln!(
            text,
            "place ids: none needed. The game has one place, so every teleport goes to it, \
             whatever id it names"
        );
        for left in &solution.left_over {
            let _ = writeln!(text, "  named by its scripts: {left}");
        }
        return text;
    }
    let _ = writeln!(text, "place ids, as the scripts tell them:");
    let mut to_do = false;
    for (entry, guess) in project.places.iter().zip(&solution.places) {
        let given = match entry.id {
            NO_ID => "no id yet".to_owned(),
            id => format!("id {id}"),
        };
        let said = match guess.id {
            Some((_, Confidence::Any)) => guess.why.clone(),
            Some((id, sure)) if id == entry.id => {
                format!("the scripts say the same ({sure}): {}", guess.why)
            }
            Some((id, sure)) => format!("the scripts say {id} ({sure}): {}", guess.why),
            None => guess.why.clone(),
        };
        let warn = differs(entry.id, guess) || entry.id == NO_ID;
        to_do |= warn;
        let mark = if warn { "warning: " } else { "" };
        let _ = writeln!(text, "  {mark}{}: {given}; {said}", entry.file.display());
        if let (NO_ID, Some((id, Confidence::Any))) = (entry.id, guess.id) {
            let _ = writeln!(text, "    as id = {id}");
        }
    }
    if to_do {
        let _ = writeln!(
            text,
            "  look at each warning, and set id under that place's [[places]] in {} if the \
             scripts are right",
            project.path.display()
        );
    }
    for conflict in &solution.conflicts {
        let _ = writeln!(text, "  warning: {conflict}");
    }
    let is_given = |id| project.places.iter().any(|entry| entry.id == id);
    let mut lost = solution.left_over.iter().filter(|left| !is_given(left.id));
    if let Some(first) = lost.next() {
        for left in std::iter::once(first).chain(lost) {
            let _ = writeln!(text, "  warning: no place has the id {left}");
        }
        let _ = writeln!(
            text,
            "  give each such id to the place it is, or add that place's file: a teleport to it \
             has nowhere to go"
        );
    }
    let untold = untold(project, reports);
    for one in &untold {
        let _ = writeln!(text, "  cannot be told: {one}");
    }
    if !untold.is_empty() {
        let _ = writeln!(
            text,
            "  check that the ids those teleports use as the game runs are ids given above"
        );
    }
    text
}
