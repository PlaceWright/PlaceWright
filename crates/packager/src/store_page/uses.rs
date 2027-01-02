//! What a game does with what it knows of its players, by its project and its scripts. The
//! privacy policy and the answers for a store are made from this alone.

use std::collections::BTreeSet;

use placewright_pack::Logins;
use placewright_payments::Use;
use placewright_roles::PlayerKeys;

use super::Keeps;
use crate::project::Project;
use crate::purchases;
use crate::report::PlaceReport;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uses {
    /// The game's name, and who makes it and how they are reached, if that is given.
    pub game: String,
    pub developer: Option<String>,
    pub contact: Option<String>,
    /// Whether it is played alone, and on a server.
    pub alone: bool,
    pub online: bool,
    /// Where a hosted game's players join, which is where its pages are.
    pub server: Option<String>,
    /// Whether the game has the menu, where a player deletes their account.
    pub menu: bool,
    /// Whether each of those is an app for Android.
    pub app_alone: bool,
    pub app_online: bool,
    pub logins: Logins,
    pub chat: bool,
    pub admin_panel: bool,
    /// Whether players join with what they send in the clear.
    pub plain: bool,
    /// Whether the scripts save anything.
    pub saves: bool,
    /// Which saved data is erased with a player's account, and the lines that save under a key
    /// that cannot be told.
    pub player_keys: Vec<PlayerKeys>,
    pub untold_keys: Vec<String>,
    /// How players pay where the game is played alone and on a server: each provider's name
    /// and what it is called. Nobody, for a game that sells nothing.
    pub paid_alone: Vec<Seller>,
    pub paid_online: Vec<Seller>,
    /// Whether any of what is paid on a server is paid each month, and who takes that where the
    /// game is played alone.
    pub paid_monthly: bool,
    pub monthly_alone: Vec<Seller>,
    /// Whether the scripts send requests over the web, to which hosts as far as is known, and
    /// what, as the developer says.
    pub asks: bool,
    pub hosts: BTreeSet<String>,
    pub sends: Option<String>,
}

/// A provider that players pay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seller {
    pub name: &'static str,
    pub title: &'static str,
}

impl Seller {
    pub fn is_google(&self) -> bool {
        self.name == "google-play"
    }
}

impl Uses {
    pub fn of(project: &Project, reports: &[PlaceReport]) -> Uses {
        let outputs = &project.outputs;
        let (app_alone, app_online) = outputs.for_android();
        let sells = purchases::of_project(reports).sells();
        let sellers = |how: Use| {
            let all = project
                .purchases
                .through()
                .iter()
                .map(|paid| paid.provider());
            let all = all.filter(|one| project.purchases.uses_of(*one, outputs).contains(&how));
            let all = all.filter(|one| sells && one.serves(how).is_ok());
            all.map(|one| Seller {
                name: one.name(),
                title: one.title(),
            })
            .collect()
        };
        let online_by = project
            .purchases
            .through()
            .iter()
            .map(|paid| paid.provider());
        let sells_monthly = sells && !project.purchases.sales.subscriptions.is_empty();
        let subscribes = |one: &Seller| {
            placewright_payments::provider(one.name).is_some_and(|by| by.subscribes(Use::Alone))
        };
        let paid_alone: Vec<Seller> = sellers(Use::Alone);
        let monthly_alone = paid_alone.iter().copied();
        let monthly_alone = monthly_alone.filter(|one| sells_monthly && subscribes(one));
        let paid_monthly = sells_monthly
            && online_by
                .filter(|one| {
                    project
                        .purchases
                        .uses_of(*one, outputs)
                        .contains(&Use::Hosted)
                })
                .any(|one| one.subscribes(Use::Hosted));
        let keeps = Keeps::of_all(reports.iter().map(|report| &report.keeps));
        let (player_keys, untold_keys) = crate::player_keys::of_project(project, reports);
        let page = &project.store_page;
        let joins = project.coordinator.as_deref().unwrap_or_default();
        let online = outputs.client || outputs.server || outputs.browser;
        Uses {
            game: project.store_title().trim().to_owned(),
            developer: page.developer.as_ref().map(|name| name.trim().to_owned()),
            contact: page.contact.as_ref().map(|mail| mail.trim().to_owned()),
            alone: outputs.standalone,
            online,
            server: (online && !joins.is_empty()).then(|| joins.trim_end_matches('/').to_owned()),
            menu: !project.options.hide_core_menu,
            app_alone,
            app_online,
            logins: project.logins.clone(),
            chat: project.options.chat,
            admin_panel: project.admin_panel,
            plain: joins.starts_with("http://"),
            saves: keeps.saves || keeps.memory,
            player_keys,
            untold_keys,
            monthly_alone: monthly_alone.collect(),
            paid_alone,
            paid_online: sellers(Use::Hosted),
            paid_monthly,
            asks: !keeps.asks.is_empty(),
            hosts: keeps.hosts,
            sends: page.sends.as_ref().map(|text| text.trim().to_owned()),
        }
    }

    /// The page on the game's server where a player deletes their account.
    pub fn deletion_page(&self) -> Option<String> {
        let server = self.server.as_deref()?;
        Some(format!("{server}/delete-account"))
    }

    /// Whether a player has an account, or a guest's number on a server, that can be deleted.
    pub fn can_delete(&self) -> bool {
        self.online || self.has_accounts()
    }

    /// Whether players make themselves known by more than a key of their device.
    pub fn has_accounts(&self) -> bool {
        self.logins.steam || self.logins.google || self.logins.email
    }
}
