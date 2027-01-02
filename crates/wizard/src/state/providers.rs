//! The providers a game's players pay through: which are chosen, what each is told, the
//! secrets that are remembered, and whose players the choice leaves unable to buy.

use std::path::Path;

use placewright_download::NamedKey;
use placewright_pack::Hash;
use placewright_packager::project::Paid;
use placewright_packager::purchases::unsubscribed;
use placewright_payments::{
    planned, provider, providers, Field, FromFile, Provider, Settings, Store, Use,
};
use placewright_roles::Platform;

use super::{capitalise, Notice, Wizard};

/// The store that a phone with Android has its games from.
pub(super) const PLAY: &str = "google-play";

/// The most bytes of a file that holds a secret.
const LARGEST_KEY_FILE: u64 = 64 * 1024;

/// `A, B and C`.
fn listed<T: AsRef<str>>(all: &[T]) -> String {
    match all {
        [] => String::new(),
        [only] => only.as_ref().to_owned(),
        [first @ .., last] => {
            let first: Vec<_> = first.iter().map(AsRef::as_ref).collect();
            format!("{} and {}", first.join(", "), last.as_ref())
        }
    }
}

/// Where a provider sells, as `Windows, Linux and browsers`.
pub fn sells_on(provider: &dyn Provider) -> String {
    let names = provider.platforms().iter().flat_map(|platform| {
        let names: &[&str] = match platform {
            Platform::Desktop => &["Windows", "Linux"],
            Platform::Browser => &["browsers"],
            Platform::Android => &["Android"],
        };
        names.iter().copied()
    });
    listed(&names.collect::<Vec<_>>())
}

/// Whether what was given for a field will not do.
fn is_wrong(field: &Field, told: &Settings) -> bool {
    let given = field.given(told);
    given.is_some_and(|given| (field.check)(given).is_err())
}

impl Wizard {
    /// Has the developer choose among these providers and not those a release offers. Those it
    /// leaves out are to come, as far as the developer is told.
    pub fn offer(&mut self, providers: &[&'static dyn Provider]) {
        self.providers = providers.to_vec();
    }

    /// The providers there are to choose from.
    pub fn offered(&self) -> &[&'static dyn Provider] {
        &self.providers
    }

    /// Those that are to come, and cannot be chosen.
    pub fn to_come(&self) -> Vec<&'static dyn Provider> {
        let is_offered = |one: &dyn Provider| {
            let mut offered = self.providers.iter();
            offered.any(|other| other.name() == one.name())
        };
        let all = planned().iter().chain(providers()).copied();
        all.filter(|one| !is_offered(*one)).collect()
    }

    /// A provider that is chosen, with what it was told.
    pub fn paid(&self, name: &str) -> Option<&Paid> {
        let mut through = self.project.purchases.through().iter();
        through.find(|paid| paid.provider().name() == name)
    }

    /// Chooses who takes the players' money, one at least. What one that is let go was told
    /// comes back with it.
    pub fn set_providers(&mut self, chosen: &[&'static dyn Provider]) {
        if chosen.is_empty() {
            return;
        }
        let is_chosen = |paid: &Paid| {
            let mut chosen = chosen.iter();
            chosen.any(|one| one.name() == paid.provider().name())
        };
        for paid in self.project.purchases.through() {
            if !is_chosen(paid) {
                let told = paid.settings.0.clone();
                self.shop.let_go.insert(paid.provider().name(), told);
            }
        }
        let let_go = std::mem::take(&mut self.shop.let_go);
        self.set_purchases(|purchases| {
            purchases.choose(chosen);
            for paid in purchases.through_mut() {
                if let (true, Some(told)) =
                    (paid.settings.is_empty(), let_go.get(paid.provider().name()))
                {
                    paid.settings.0.clone_from(told);
                }
            }
        });
        self.shop.let_go = let_go;
        // What stopped the step may do so no more.
        self.notice = None;
        self.follow_app_ids();
        self.recall_secrets();
    }

    /// Chooses one more, or lets one go; the last of them stays.
    pub fn choose_provider(&mut self, provider: &'static dyn Provider, on: bool) {
        let through = self.project.purchases.through().iter();
        let mut chosen: Vec<_> = through.map(Paid::provider).collect();
        chosen.retain(|one| one.name() != provider.name());
        if on {
            if self.paid(provider.name()).is_some() {
                return;
            }
            chosen.push(provider);
        }
        self.set_providers(&chosen);
    }

    /// The ways of playing that a chosen provider is paid in, with the outputs made.
    pub fn uses_of(&self, name: &str) -> Vec<Use> {
        let purchases = &self.project.purchases;
        let paid = self.paid(name);
        paid.map(|paid| purchases.uses_of(paid.provider(), &self.project.outputs))
            .unwrap_or_default()
    }

    /// What a chosen provider is asked for: what the outputs need, and what was given and will not do, with which the project cannot be saved.
    pub fn provider_fields(&self, name: &str) -> Vec<&'static Field> {
        let Some(paid) = self.paid(name) else {
            return Vec::new();
        };
        let uses = self.uses_of(name);
        let fields = paid.provider().fields().iter();
        let asked = |field: &&Field| field.is_for(&uses) || is_wrong(field, &paid.settings);
        fields.filter(asked).collect()
    }

    /// What a provider is told, by its field's key; empty for nothing. What will not do is
    /// kept, and stops the step with the provider's words. Another client id or the like
    /// brings back the secret remembered for it.
    pub fn set_provider_field(&mut self, name: &str, key: &str, given: &str) {
        let given = given.trim();
        let Some(paid) = self.paid(name) else {
            return;
        };
        let mut fields = paid.provider().fields().iter();
        let is_secret = fields.any(|field| field.key == key && field.secret);
        let relayed = self.project.purchases.relayed();
        let is_relayed = relayed.is_some_and(|paid| paid.provider().name() == name);
        self.set_purchases(|purchases| {
            let mut through = purchases.through_mut().iter_mut();
            if let Some(paid) = through.find(|paid| paid.provider().name() == name) {
                if given.is_empty() {
                    paid.settings.remove(key);
                } else {
                    paid.settings.insert(key.to_owned(), given.to_owned());
                }
            }
            if is_secret && is_relayed {
                // The relay has the one from before.
                purchases.relay.version = None;
            }
        });
        if is_secret {
            let typed = (name.to_owned(), key.to_owned());
            self.shop.typed_secrets.insert(typed);
        } else {
            self.recall_secrets();
        }
    }

    /// Gives a field by the file its service made. What is wrong with the file is told
    /// without repeating any of it.
    pub fn give_key_file(&mut self, name: &str, key: &str, path: &Path) -> Result<(), String> {
        let Some(paid) = self.paid(name) else {
            return Ok(());
        };
        let provider = paid.provider();
        let field = provider.fields().iter().find(|field| field.key == key);
        let (Some(field), Some(from_file)) = (field, provider.key_file(key)) else {
            return Ok(());
        };
        let given = self.read_key_file(field.label, &from_file, path)?;
        self.set_provider_field(name, key, &given);
        Ok(())
    }

    /// What is given of a key's file, which is told as read.
    fn read_key_file(
        &mut self,
        label: &str,
        from_file: &FromFile,
        path: &Path,
    ) -> Result<String, String> {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let text = match std::fs::metadata(path) {
            Ok(about) if about.len() > LARGEST_KEY_FILE => Err("it is too large".to_owned()),
            _ => std::fs::read(path).map_err(|error| error.to_string()),
        };
        let text = match text {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(why) => return self.refuse(format!("{file} cannot be read: {why}.")),
        };
        match (from_file.read)(text.trim_start_matches('\u{feff}')) {
            Ok(given) => {
                self.done(format!("The {label} was read from {file}."));
                Ok(given)
            }
            Err(why) => self.refuse(format!("{file} will not do. The {label} {why}.")),
        }
    }

    /// The store that the developer's own key is for: of a provider that something is sold
    /// through, and Google Play for a game that is to be there, whether it sells or not.
    pub fn store_of(&self, name: &str) -> Option<(&'static dyn Provider, &'static Store)> {
        let is_there = name == PLAY && self.is_on_android() && self.publishes_on_play();
        let sells = self.store_used(name).is_some();
        let provider = provider(name).filter(|_| sells || is_there)?;
        Some((provider, provider.store()?))
    }

    /// The ids of the apps that key is for.
    pub(super) fn apps_of(&self, name: &str) -> Option<String> {
        let given = self.paid(name).and_then(|paid| {
            let key = paid.provider().app_ids()?;
            paid.settings.get(key).cloned()
        });
        given.or_else(|| self.apps_made().filter(|_| name == PLAY))
    }

    /// The developer's own key to a provider's store. It is no setting of the project's: no
    /// build is made with it, and nothing but sending and its check is given it.
    pub(super) fn store_key(&self, name: &str) -> Option<&str> {
        self.shop.store_keys.get(name).map(String::as_str)
    }

    pub fn has_store_key(&self, name: &str) -> bool {
        self.store_key(name).is_some()
    }

    /// What the store knows that key's account by, which is no secret.
    pub fn store_account(&self, name: &str) -> Option<String> {
        let store = provider(name)?.store()?;
        (store.account)(self.store_key(name)?)
    }

    /// Takes that key from its file; `None` forgets it.
    pub fn give_store_key(&mut self, name: &str, path: Option<&Path>) -> Result<(), String> {
        let Some((provider, store)) = self.store_of(name) else {
            return Ok(());
        };
        let given = match path {
            Some(path) => Some(self.read_key_file(store.key.label, &store.file, path)?),
            None => None,
        };
        match &given {
            Some(key) => self.shop.store_keys.insert(provider.name(), key.clone()),
            None => self.shop.store_keys.remove(provider.name()),
        };
        self.shop.typed_store_keys = true;
        if self.saved.is_some() {
            self.remember_store_keys();
        }
        Ok(())
    }

    /// What is wrong with the game's server having the same account as the developer.
    pub fn shares_store_key(&self, name: &str) -> Option<&'static str> {
        let paid = self.paid(name)?;
        let server = paid.provider().account(&paid.settings)?;
        let uses_it = self.uses_of(name).contains(&Use::Hosted);
        let is_same = self.store_account(name)? == server;
        (uses_it && is_same).then(|| paid.provider().store().map(|store| store.shared))?
    }

    /// The name that key is remembered under: each game of a developer's has one of its own.
    fn store_key_name(&self, provider: &dyn Provider) -> Option<String> {
        let store = provider.store()?;
        let apps = self.apps_of(provider.name())?;
        let hash = Hash::of(apps.as_bytes()).to_string();
        Some(format!(
            "{} {} {}",
            provider.name(),
            store.key.key,
            &hash[..16]
        ))
    }

    /// The providers whose stores this game may have such a key for.
    fn with_stores(&self) -> Vec<&'static dyn Provider> {
        let through = self.project.purchases.through().iter();
        let mut all: Vec<_> = through.map(Paid::provider).collect();
        let has_play = all.iter().any(|one| one.name() == PLAY);
        all.extend(provider(PLAY).filter(|_| self.is_on_android() && !has_play));
        all
    }

    pub(super) fn recall_store_keys(&mut self) {
        if self.shop.typed_store_keys {
            return;
        }
        for provider in self.with_stores() {
            let name = self.store_key_name(provider);
            let mut kept = self.assets.secrets.iter();
            // One of an app that had another id is as good.
            if let Some(kept) = kept.find(|kept| Some(&kept.name) == name.as_ref()) {
                let key = kept.key.expose().to_owned();
                self.shop.store_keys.insert(provider.name(), key);
            }
        }
    }

    pub(super) fn remember_store_keys(&mut self) {
        let stores = self.with_stores().into_iter();
        let all: Vec<_> = stores
            .filter_map(|provider| {
                let given = self.store_key(provider.name()).map(str::to_owned);
                Some((self.store_key_name(provider)?, given))
            })
            .collect();
        let is_typed = std::mem::take(&mut self.shop.typed_store_keys);
        for (name, given) in all {
            let store = self.assets.services.as_ref().map(|all| &all.secrets);
            let kept = &mut self.assets.secrets;
            let result = match given.map(|given| NamedKey::new(&name, &given)) {
                Some(Ok(key)) if !kept.contains(&key) => {
                    crate::keys::put(kept, &key);
                    store.map_or(Ok(()), |store| store.save(&key))
                }
                None if is_typed => {
                    kept.retain(|kept| kept.name != name);
                    store.map_or(Ok(()), |store| store.remove(&name))
                }
                _ => Ok(()),
            };
            if let Err(why) = result {
                self.notice = Some(Notice::Refused(format!(
                    "The key that uploads your game is not remembered: {why}."
                )));
            }
        }
    }

    /// The name a secret is remembered under: what else the provider is told for the same
    /// ways of playing is part of it, as each app of a developer's has a secret of its own.
    /// `None` while some of that is still to be given.
    fn secret_name(paid: &Paid, secret: &Field) -> Option<String> {
        let provider = paid.provider();
        let mut told = String::new();
        let fields = provider.fields().iter().filter(|field| !field.secret);
        for field in fields.filter(|field| field.is_for(secret.needed)) {
            told.push_str(field.given(&paid.settings)?);
            told.push('\n');
        }
        let hash = Hash::of(told.as_bytes()).to_string();
        Some(format!(
            "{} {} {}",
            provider.name(),
            secret.key,
            &hash[..16]
        ))
    }

    /// The providers' secrets, each with its name if it can have one.
    fn secrets(&self) -> Vec<(&'static dyn Provider, &'static Field, Option<String>)> {
        let through = self.project.purchases.through().iter();
        through
            .flat_map(|paid| {
                let fields = paid.provider().fields().iter();
                let secrets = fields.filter(|field| field.secret);
                secrets.map(|field| (paid.provider(), field, Wizard::secret_name(paid, field)))
            })
            .collect()
    }

    /// Takes the secrets remembered for what the providers are told now, but for one the
    /// developer gave.
    pub(super) fn recall_secrets(&mut self) {
        self.recall_store_keys();
        for (provider, field, name) in self.secrets() {
            let typed = (provider.name().to_owned(), field.key.to_owned());
            if self.shop.typed_secrets.contains(&typed) {
                continue;
            }
            let mut kept = self.assets.secrets.iter();
            let kept = kept.find(|kept| Some(&kept.name) == name.as_ref());
            let mut through = self.project.purchases.through_mut().iter_mut();
            let Some(paid) = through.find(|paid| paid.provider().name() == provider.name()) else {
                continue;
            };
            match kept {
                Some(kept) => {
                    let secret = kept.key.expose().to_owned();
                    paid.settings.insert(field.key.to_owned(), secret);
                }
                // A file names its account itself, and is as good for another app.
                None if provider.key_file(field.key).is_some() => {}
                None => drop(paid.settings.remove(field.key)),
            }
        }
    }

    /// Remembers the secrets given, as the project is saved: its file has none.
    pub(super) fn remember_secrets(&mut self) {
        self.remember_store_keys();
        for (provider, field, name) in self.secrets() {
            // One typed before the client id waits for it.
            let Some(name) = name else {
                continue;
            };
            let typed = (provider.name().to_owned(), field.key.to_owned());
            let is_typed = self.shop.typed_secrets.remove(&typed);
            let paid = self.paid(provider.name());
            let given = paid.and_then(|paid| paid.settings.get(field.key).cloned());
            let store = self.assets.services.as_ref().map(|all| &all.secrets);
            let kept = &mut self.assets.secrets;
            let result = match given.map(|given| NamedKey::new(&name, &given)) {
                Some(Ok(key)) if !kept.contains(&key) => {
                    crate::keys::put(kept, &key);
                    store.map_or(Ok(()), |store| store.save(&key))
                }
                None if is_typed => {
                    kept.retain(|kept| kept.name != name);
                    store.map_or(Ok(()), |store| store.remove(&name))
                }
                _ => Ok(()),
            };
            if let Err(why) = result {
                self.notice = Some(Notice::Refused(format!(
                    "The project is saved, but the {} is not remembered: {why}.",
                    field.label
                )));
            }
        }
    }

    /// Where the providers' secrets are remembered, in words.
    pub fn secret_place(&self) -> String {
        let services = self.assets.services.as_ref();
        let place = services.map(|services| services.secrets.place());
        place.unwrap_or_else(|| "until this window closes".to_owned())
    }

    /// The outputs whose players are on a platform and are sold to, by name.
    fn selling_on(&self, platform: Platform) -> Vec<String> {
        let o = &self.project.outputs;
        let (alone, client) = (o.standalone && self.project.purchases.sells_alone, o.client);
        let (desktop, android) = (Platform::Desktop, Platform::Android);
        let all = [
            (
                "single-player game",
                alone,
                desktop,
                [
                    (o.standalone_windows, "Windows"),
                    (o.standalone_linux, "Linux"),
                ],
            ),
            (
                "client",
                client,
                desktop,
                [(o.client_windows, "Windows"), (o.client_linux, "Linux")],
            ),
            (
                "single-player game",
                alone,
                android,
                [(o.standalone_android, "Android"), (false, "")],
            ),
            (
                "client",
                client,
                android,
                [(o.client_android, "Android"), (false, "")],
            ),
        ];
        let mut made = Vec::new();
        for (name, is_made, on, systems) in all {
            let systems = systems.iter().filter(|(ticked, _)| is_made && *ticked);
            let systems: Vec<_> = systems.map(|(_, system)| *system).collect();
            if on == platform && !systems.is_empty() {
                made.push(format!("the {name} for {}", listed(&systems)));
            }
        }
        if platform == Platform::Browser && o.browser {
            made.push("the browser client".to_owned());
        }
        made
    }

    /// Whose players cannot buy anything, with the outputs and the providers chosen, and what
    /// to do about it.
    pub fn players_who_cannot_buy(&self) -> Option<String> {
        if !self.sells() {
            return None;
        }
        let purchases = &self.project.purchases;
        let all = [Platform::Desktop, Platform::Browser, Platform::Android];
        let left: Vec<_> = all
            .into_iter()
            .filter(|platform| purchases.serving(*platform).is_none())
            .filter(|platform| !self.selling_on(*platform).is_empty())
            .collect();
        let made: Vec<_> = left.iter().flat_map(|on| self.selling_on(*on)).collect();
        if made.is_empty() {
            return None;
        }
        let through = purchases.through().iter();
        let titles: Vec<_> = through.map(|paid| paid.provider().title()).collect();
        let serves = |one: &&&'static dyn Provider| {
            let mut left = left.iter();
            left.any(|platform| one.platforms().contains(platform))
        };
        let offered: Vec<_> = self.providers.iter().filter(serves).collect();
        let to_come = self.to_come();
        let to_come: Vec<_> = to_come.iter().filter(serves).collect();
        let what = match (offered.first(), to_come.first()) {
            (Some(one), _) => format!(" Tick {} too to sell to them.", one.title()),
            (None, Some(one)) => format!(" {}, which does, is not available yet.", one.title()),
            (None, None) => String::new(),
        };
        Some(format!(
            "Players of {} cannot buy anything: {} does not sell there.{what}",
            listed(&made),
            listed(&titles)
        ))
    }

    /// What the developer is to know of the providers chosen, with the outputs chosen: whose
    /// players cannot buy, which provider is of no use, and where a store sells at all.
    pub fn purchase_warnings(&self) -> Vec<String> {
        let mut warnings: Vec<_> = self.players_who_cannot_buy().into_iter().collect();
        if !self.sells() || self.sells_in().is_empty() {
            return warnings;
        }
        for paid in self.project.purchases.through() {
            let provider = paid.provider();
            let mut on = provider.platforms().iter();
            let is_made = on.any(|platform| !self.selling_on(*platform).is_empty());
            let title = provider.title();
            if paid.sells_by_device() && is_made {
                warnings.push(format!(
                    "{title} sells only in copies installed from {title}. In an APK you hand out \
                     yourself nobody can buy but the testers you name there."
                ));
            }
            // The client of a server made alone is made elsewhere.
            let is_unused = self.uses_of(provider.name()).is_empty();
            if !is_made && (is_unused || paid.sells_by_device()) {
                let on = sells_on(provider);
                warnings.push(format!(
                    "{title} is used by builds for {on} alone, and none that sells is being made. \
                     Tick one in the Outputs step, or leave {title} out."
                ));
            }
        }
        let gaps = unsubscribed(&self.project, self.sold_found());
        warnings.extend(gaps.iter().map(|gap| format!("{}.", capitalise(gap))));
        warnings
    }
}
