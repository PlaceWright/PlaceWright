//! What is worked out for a project's places, set beside the ids the project gives.

use std::fmt::Write as _;

use super::solve::START_WORDS;
use super::{solve, Confidence, Facts, PlaceGuess, Solution};
use crate::project::{self, PlaceEntry, Project, NO_ID, ONLY_ID};
use crate::report::PlaceReport;

/// Works out the ids of a project's places from their reports, in the project's order.
/// `settled` holds, for each place, the id not to doubt, if there is one: with none, the
/// answer is what the scripts alone say.
pub fn of_project(project: &Project, reports: &[PlaceReport], settled: &[Option<u64>]) -> Solution {
    let places: Vec<_> = project.places.iter().zip(reports).collect();
    let files: Vec<String> = places
        .iter()
        .map(|(entry, _)| project.place_name(entry))
        .collect();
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

/// Which of a project's places players most likely start in, by its place in the
/// project, with why in words: the one whose file is named as such a place is, `Lobby`
/// or `MainMenu`, and the one far smaller than the rest. None for a game of one place,
/// and where the clues tell nothing or tell of several.
pub fn likely_start(project: &Project, reports: &[PlaceReport]) -> Option<(usize, String)> {
    if project.places.len() < 2 || project.places.len() != reports.len() {
        return None;
    }
    let named: Vec<Option<String>> = project
        .places
        .iter()
        .map(|entry| {
            let words = crate::scripts::words_of(&project.place_name(entry));
            words
                .into_iter()
                .find(|word| START_WORDS.contains(&word.as_str()))
        })
        .collect();
    let mut sizes: Vec<(usize, usize)> = reports.iter().map(|r| r.instances).enumerate().collect();
    sizes.sort_by_key(|&(_, size)| size);
    // Half the next one's size or less is far smaller, and no chance.
    let smallest = (sizes[0].1 * 2 <= sizes[1].1).then_some(sizes[0].0);
    let score = |n: usize| 2 * usize::from(named[n].is_some()) + usize::from(smallest == Some(n));
    let best = (0..reports.len())
        .map(score)
        .max()
        .filter(|&best| best > 0)?;
    let mut with_best = (0..reports.len()).filter(|&n| score(n) == best);
    let (n, None) = (with_best.next()?, with_best.next()) else {
        return None;
    };
    let why = match (&named[n], smallest == Some(n)) {
        (Some(word), true) => format!("its file is named `{word}`, and it is far the smallest"),
        (Some(word), false) => format!("its file is named `{word}`"),
        (None, _) => "it is far smaller than the others".to_owned(),
    };
    Some((n, why))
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
                true => format!("{}: {one}", project.place_name(entry)),
                false => one.to_string(),
            });
        }
    }
    all
}

/// That the `placeId` in a place's Rojo project is another than the place's id, if it is.
/// A place that was given no id has none to differ from.
pub fn stated_otherwise(
    project: &Project,
    entry: &PlaceEntry,
    report: &PlaceReport,
) -> Option<String> {
    let stated = report.stated_id.as_ref()?;
    let none = entry.id == NO_ID || (project.places.len() == 1 && entry.id == ONLY_ID);
    (!none && stated.id != entry.id).then(|| {
        format!(
            "{}:{}: its `placeId` is {}, and the id of the place in {} is {}. Rojo alone goes \
             by `placeId`: correct the one that is wrong",
            stated.file.display(),
            stated.line,
            stated.id,
            project::FILE_NAME,
            entry.id
        )
    })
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
