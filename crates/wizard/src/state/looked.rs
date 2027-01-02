//! What went wrong as products and passes were looked up, told together: the fault that
//! matters most by name, with how many have it, and each kind of fault in full.

use placewright_download::{scope_of, Failure, SCOPE};
use placewright_payments::Fault;
use placewright_roles::Goods;

use super::purchases::name_of;
use super::Sold;

/// The kinds of failure, those of them all first.
fn rank(failure: &Failure) -> u8 {
    match failure {
        Failure::NeedsKey => 0,
        Failure::KeyRefused => 1,
        Failure::MissingScope => 2,
        Failure::NotPermitted(_) => 3,
        Failure::Network(_) => 4,
        Failure::RateLimited(_) => 5,
        Failure::NotFound => 6,
        Failure::Moderated | Failure::Refused(_) | Failure::Disk(_) => 7,
    }
}

/// The permissions a key needs to look these up.
fn scopes(failed: &[(Sold, &Failure)]) -> String {
    let has = |goods| failed.iter().any(|((of, _), _)| *of == goods);
    let needed = Goods::ALL.into_iter().filter(|goods| has(*goods));
    let needed: Vec<_> = needed
        .map(|goods| format!("`{}`", scope_of(goods)))
        .collect();
    needed.join(" and ")
}

/// Why these of `all` were not fetched for `experience`; none if none failed.
pub(super) fn fault(
    failed: &[(Sold, &Failure)],
    all: usize,
    experience: Option<u64>,
) -> Option<Fault> {
    let mut ranks: Vec<_> = failed.iter().map(|(_, why)| rank(why)).collect();
    ranks.sort_unstable();
    ranks.dedup();
    let experience = experience.map_or("this experience".to_owned(), |id| {
        format!("the experience `{id}`")
    });
    let faults = ranks.into_iter().filter_map(|kind| {
        let same = failed.iter().filter(|(_, why)| rank(why) == kind);
        let same: Vec<_> = same.copied().collect();
        one(&same, all, &experience)
    });
    faults.reduce(|mut first, more| {
        first.why.push(' ');
        first.why.push_str(&more.why);
        first
    })
}

/// The fault of those that failed alike.
fn one(same: &[(Sold, &Failure)], all: usize, experience: &str) -> Option<Fault> {
    let count = same.len();
    let why = same.first()?.1;
    let ids = || {
        let name = |((goods, id), _): &(Sold, &Failure)| {
            let id = goods.id_text(i64::try_from(*id).unwrap_or(0));
            format!("{} `{id}`", name_of(*goods))
        };
        same.iter().map(name).collect::<Vec<_>>().join(", ")
    };
    Some(match why {
        Failure::NeedsKey => Fault::new("No API key", "Add an API key below."),
        Failure::KeyRefused => Fault::new(
            "API key refused",
            "Roblox refused the API key. Check that it was copied whole, has not expired and may \
             be used from this address, or make a new one.",
        ),
        Failure::MissingScope => {
            let scopes = scopes(same);
            let why = format!(
                "The API key lacks the permission {scopes}. Edit the key on Roblox, give it that for \
                 {experience}, and fetch again."
            );
            Fault::new(format!("Key lacks {scopes}"), why)
        }
        Failure::NotPermitted(_) => Fault::new(
            "Key is not for this experience",
            format!(
                "Roblox does not let the API key read {experience}. Check the Experience id, and \
                 that the key has {} for that experience.",
                scopes(same)
            ),
        ),
        Failure::Network(why) => Fault::new(
            "Roblox not reached",
            format!("Roblox could not be reached: {why}. Check the connection and fetch again."),
        ),
        Failure::RateLimited(_) => Fault::new(
            "Too many requests",
            "Roblox takes no more requests for now. Wait a minute and fetch again.",
        ),
        Failure::NotFound if count == all && all > 1 => Fault::new(
            format!("None of {all} found in this experience"),
            format!(
                "Roblox finds none of these products and passes in {experience}. Check the \
                 Experience id: it is the id of the experience, and not of its start place."
            ),
        ),
        Failure::NotFound => Fault::new(
            format!("{count} of {all} not found in this experience"),
            format!(
                "Roblox does not find these in {experience}: {}. Type their details below, or \
                 remove them.",
                ids()
            ),
        ),
        other => Fault::new(
            format!("{count} of {all} not fetched"),
            format!("Roblox did not give these: {} ({other}).", ids()),
        ),
    })
}

/// Why an icon could not be downloaded, in a few words.
pub fn icon_words(failure: &Failure) -> String {
    match failure {
        Failure::NeedsKey => "there is no API key".to_owned(),
        Failure::KeyRefused => "the API key was refused".to_owned(),
        Failure::MissingScope => format!("the API key lacks `{SCOPE}`"),
        Failure::NotPermitted(_) => "the API key's account may not download it".to_owned(),
        Failure::NotFound => format!("Roblox has none of its id, or the API key lacks `{SCOPE}`"),
        Failure::Moderated => "Roblox has taken it down".to_owned(),
        Failure::Network(_) => "Roblox could not be reached".to_owned(),
        Failure::RateLimited(_) => "Roblox takes no more requests for now".to_owned(),
        Failure::Refused(why) | Failure::Disk(why) => why.clone(),
    }
}
