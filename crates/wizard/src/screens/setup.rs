//! The guided setup on the Purchases and the Android step: a stage for each thing to set up,
//! which says what to do, opens the page it is done on, takes what the developer copied there
//! and asks the service whether it is right. A stage that is done folds shut, and the next that
//! is not opens.

use std::path::PathBuf;

use eframe::egui::{self, Ui};
use placewright_payments::google_play::catalog::Prices;
use placewright_payments::{hosts, Field, Provider, Settings, Step, Use};

use super::Dialogs;
use crate::state::{plural, sells_on, App, Stage, Stands, Tick, Wizard};
use crate::style;

/// How wide the names of the stages' settings are, their fields, and the stages' titles.
pub(super) const NAMES: f32 = 176.0;
pub(super) const FIELD: f32 = 320.0;
const TITLES: f32 = 330.0;

/// For how long a stage is brought into view, in seconds: as it opens.
const BRINGS: f64 = 0.4;

/// How a developer lets the wizard look up what they sell.
const CATALOG: &[Step] = &[
    Step::on(
        "Create an API key on your own account, not on a group, or edit the one you have. Add \
         your experience to it with the permissions `developer-product:read` and \
         `game-pass:read`, and `universe.subscription-product:read` if it has subscriptions, and \
         give it `legacy-asset:manage` for the icons.",
        "Open your API keys",
        "https://create.roblox.com/dashboard/credentials",
    ),
    Step::plain("Copy the key into the box below. It is shown once."),
    Step::on(
        "Find the experience, open its menu, click `Copy Universe ID` and paste it below.",
        "Open your experiences",
        "https://create.roblox.com/dashboard/creations",
    ),
];

/// What says that the single-player game sells nothing.
const SELL_NOTHING: &str = "Sell nothing in the single-player game";
const ALONE_HELP: &str = "On a computer players of the single-player game pay through a relay, \
    which you put on a host below. What a player bought is kept in their save, on that device \
    alone: a lost save or another device does not bring it back. A subscription goes on being \
    charged then, which the game tells players before they pay. A game that sells nothing needs \
    no relay, and tells a player who wants to buy that it is not for sale.";

/// Who takes the players' money: one or more of those there are, each for the systems it
/// sells on.
pub(super) fn paid_through(ui: &mut Ui, wizard: &mut Wizard) {
    let (offered, to_come) = (wizard.offered().to_vec(), wizard.to_come());
    if offered.len() + to_come.len() < 2 {
        return;
    }
    let all = offered.iter().chain(&to_come);
    let all = all.map(|one| format!("{}: {}.", one.title(), sells_on(*one)));
    let help = format!(
        "Who takes your players' money and passes it on to you. Each player pays through the one \
         that sells on what they play on. {}",
        all.collect::<Vec<_>>().join(" ")
    );
    style::setting(ui, "Paid through", NAMES, &help, |ui, _| {
        for one in offered {
            let is_on = wizard.paid(one.name()).is_some();
            let mut on = is_on;
            ui.checkbox(&mut on, one.title()).on_hover_text(&help);
            if on != is_on {
                wizard.choose_provider(one, on);
            }
        }
        for one in to_come {
            let words = format!("{} (not available yet)", one.title());
            ui.add_enabled(false, egui::Checkbox::new(&mut false, words));
        }
    });
}

/// Whether the single-player game sells anything.
pub(super) fn alone(ui: &mut Ui, wizard: &mut Wizard) {
    let mut sells = wizard.project().purchases.sells_alone;
    style::setting(ui, "Single-player game", NAMES, ALONE_HELP, |ui, _| {
        ui.radio_value(&mut sells, true, "Sells what is listed");
        ui.radio_value(&mut sells, false, "Sells nothing");
    });
    wizard.set_sells_alone(sells);
}

/// Draws these stages, and opens the first that there is something to do in.
pub(super) fn show(
    ui: &mut Ui,
    wizard: &mut Wizard,
    dialogs: &mut dyn Dialogs,
    stages: Vec<Stage>,
) {
    let stands: Vec<_> = stages.iter().map(|stage| wizard.stands(*stage)).collect();
    // The one to do now, which opens as the one before it is done.
    let fetches = wizard.looking_up().is_some() || wizard.downloading_icons().is_some();
    let busy = wizard.setting_up().map(|(stage, ..)| stage);
    let busy = busy.or(fetches.then_some(Stage::Catalog));
    // The one Next was held up by.
    let shown = wizard.take_shown();
    let bring = ui.scope_id().with("bring into view");
    let now = ui.input(|input| input.time);
    if let Some(stage) = shown {
        ui.data_mut(|data| data.insert_temp(bring, (stage, now + BRINGS)));
    }
    let brought = ui.data(|data| data.get_temp::<(Stage, f64)>(bring));
    let brought = brought.filter(|(_, until)| now <= *until);
    let undone = |(stage, stands): (&Stage, &Stands)| match stands {
        Stands::Done(_) | Stands::Later(_) | Stands::Warned(_) => false,
        // Nothing holds the developer up until the list is sent, so the stage has to say it.
        Stands::Given => matches!(stage, Stage::Products(_)),
        _ => true,
    };
    let next = stages.iter().zip(&stands).position(undone);
    let next = next.map(|at| stages[at]);
    let memory = ui.scope_id().with("next stage");
    let last = ui.data(|data| data.get_temp::<Option<Stage>>(memory));
    // Nothing opens or folds under the hands of someone who is typing.
    let typing = ui.ctx().text_edit_focused() && last.is_some();
    let moved = last != Some(next) && !typing;
    if !typing {
        ui.data_mut(|data| data.insert_temp(memory, next));
    }
    for (at, (stage, stands)) in stages.into_iter().zip(stands).enumerate() {
        if at > 0 {
            ui.separator();
        }
        let title = format!("{}. {}", at + 1, wizard.stage_title(stage));
        // Told once, as it comes to be so: the developer may open any of them.
        let done = matches!(stands, Stands::Done(_));
        let known = ui.scope_id().with(("stage is done", stage));
        let was_done = ui.data(|data| data.get_temp::<bool>(known));
        if !typing {
            ui.data_mut(|data| data.insert_temp(known, done));
        }
        let is_next = moved && next == Some(stage);
        let open = if is_next || busy == Some(stage) || shown == Some(stage) {
            Some(true)
        } else if done && was_done != Some(true) && !typing {
            Some(false)
        } else {
            None
        };
        let is_asked = match stage {
            Stage::Provider(name) => !wizard.asks_nothing(name),
            Stage::StoreKey(name) => wizard.has_store_key(name),
            Stage::Host => true,
            _ => false,
        };
        let line = style::stage(
            ui,
            wizard,
            &style::StageLine {
                name: &stage_name(stage),
                title: &title,
                title_width: TITLES,
                open,
            },
            |ui| head(ui, is_asked, stage, &stands),
            |ui, wizard| says(ui, wizard, stage, &stands),
            |ui, wizard| {
                if let Stands::Done(said) = &stands {
                    if !said.is_empty() {
                        style::done_text(ui, said);
                    }
                }
                match stage {
                    Stage::Provider(name) => provider(ui, wizard, dialogs, name),
                    Stage::Catalog => catalog(ui, wizard, dialogs),
                    Stage::Host => host(ui, wizard, dialogs),
                    Stage::Relay => relay(ui, wizard, dialogs),
                    Stage::Products(name) => products(ui, wizard, name),
                    Stage::StoreKey(name) => store_key(ui, wizard, dialogs, name),
                    _ => super::android::stage(ui, wizard, dialogs, stage),
                }
            },
        );
        if brought.is_some_and(|(of, _)| of == stage) {
            // Until it has opened, as there is no room to scroll it up before that.
            line.scroll_to_me(Some(egui::Align::Min));
            ui.ctx().request_repaint();
        }
    }
}

fn stage_name(stage: Stage) -> String {
    match stage {
        Stage::Provider(name) => format!("provider {name}"),
        Stage::Catalog => "catalog".to_owned(),
        Stage::Host => "host".to_owned(),
        Stage::Relay => "relay".to_owned(),
        Stage::Products(name) => format!("products {name}"),
        Stage::StoreKey(name) => format!("store key {name}"),
        other => format!("{other:?}"),
    }
}

/// How a stage stands, on its own line: a word or two, or the name of what is wrong.
fn head(ui: &mut Ui, is_asked: bool, stage: Stage, stands: &Stands) {
    match stands {
        Stands::ToDo => style::muted(ui, "To do"),
        Stands::Given if matches!(stage, Stage::Products(_)) => style::muted(ui, "Not sent"),
        Stands::Given => style::muted(ui, "Not checked"),
        Stands::Behind => style::warning_text(ui, "Out of date"),
        Stands::Done(_) => style::done_text(ui, if is_asked { "Checked" } else { "Done" }),
        Stands::Wrong(fault) => style::error_text(ui, &fault.short),
        Stands::Part(done, of) => style::muted(ui, &format!("{done} of {of} done")),
        Stands::Later(when) => style::muted(ui, when),
        Stands::Warned(fault) => style::warning_text(ui, &fault.short),
    };
}

/// Under a stage's line: what the service is being asked, or what is wrong and what to do
/// about it.
fn says(ui: &mut Ui, wizard: &mut Wizard, stage: Stage, stands: &Stands) {
    if stage == Stage::Catalog && fetching(ui, wizard) {
        return;
    }
    let asked = wizard.setting_up().filter(|(of, ..)| *of == stage);
    let asked = asked.map(|(_, what, done, stopping)| (what.to_owned(), done, stopping));
    if let Some((what, done, stopping)) = asked {
        style::under_stage(ui, |ui| {
            ui.horizontal(|ui| {
                if style::secondary_button(ui, "Stop", !stopping).clicked() {
                    wizard.stop_setting_up();
                }
                match stopping {
                    true => ui.label("Stopping after this request"),
                    false => ui.label(format!("{what}...")),
                };
            });
            style::wide_progress(ui, done);
        });
        return;
    }
    match stands {
        Stands::Wrong(fault) => {
            style::under_stage(ui, |ui| drop(style::error_text(ui, &fault.why)));
        }
        Stands::Warned(fault) => {
            style::under_stage(ui, |ui| drop(style::warning_text(ui, &fault.why)));
        }
        Stands::Behind => style::under_stage(ui, |ui| {
            let why = match stage {
                Stage::Products(_) => {
                    "What you sell or a setting has changed since it was sent. Send it again."
                }
                Stage::Policy | Stage::StorePage => super::store_page::behind(stage),
                _ => {
                    "What you sell, a setting or PlaceWright has changed since the relay was \
                     deployed. Deploy it again: one from before subscriptions sells none."
                }
            };
            style::warning_text(ui, why);
        }),
        _ => {}
    }
}

/// How far fetching what is sold is, or its icons, while either goes on.
fn fetching(ui: &mut Ui, wizard: &mut Wizard) -> bool {
    let (what, (done, of), icons) = match (wizard.looking_up(), wizard.downloading_icons()) {
        (Some(run), _) => ("Fetching product details", run, false),
        (None, Some(run)) => ("Downloading the icons", run, true),
        (None, None) => return false,
    };
    style::under_stage(ui, |ui| {
        ui.horizontal(|ui| {
            if style::secondary_button(ui, "Stop", true).clicked() {
                match icons {
                    true => wizard.stop_downloading(),
                    false => wizard.stop_looking_up(),
                }
            }
            style::progress(ui, done, of, &format!("{what}: {done} of {of}"));
        });
    });
    true
}

/// Steps to be done one after another, each numbered as it is drawn.
#[derive(Clone, Default)]
pub(super) struct Steps(usize);

impl Steps {
    pub fn say(&mut self, ui: &mut Ui, what: &str) {
        self.0 += 1;
        style::text(ui, &format!("{}. {what}", self.0));
    }
}

/// A button that opens a page, under the step it is for.
pub(super) fn page(ui: &mut Ui, dialogs: &mut dyn Dialogs, name: &str, address: &str) {
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        let open = style::secondary_button(ui, name, true);
        if open.on_hover_text(address).clicked() {
            dialogs.open_page(address);
        }
    });
}

/// The steps that lead to what is to be pasted, with a button for each page.
fn steps(ui: &mut Ui, all: &[Step], told: &Settings, dialogs: &mut dyn Dialogs) {
    let mut steps = Steps::default();
    for step in all.iter().filter(|step| step.is_for(told)) {
        steps.say(ui, step.say);
        if let Some((name, address)) = step.page {
            page(ui, dialogs, name, address);
        }
    }
    style::space_group(ui);
}

/// One thing a service needs, as it declares it. `kept` says where a secret is kept. Gives
/// what was typed or chosen.
fn field(ui: &mut Ui, field: &Field, kept: &str, told: &Settings) -> Option<String> {
    let mut changed = None;
    let help = match field.secret {
        true => format!("{} {kept}", field.help),
        false => field.help.to_owned(),
    };
    style::setting(ui, field.label, NAMES, &help, |ui, label| {
        if !field.choices.is_empty() {
            let mut picked = field.given(told).unwrap_or_default();
            let before = picked;
            let shown = field.choices.iter().find(|(value, _)| *value == picked);
            egui::ComboBox::from_id_salt(field.key)
                .selected_text(shown.map_or("", |(_, title)| title))
                .show_ui(ui, |ui| {
                    for (value, title) in field.choices {
                        ui.selectable_value(&mut picked, *value, *title);
                    }
                })
                .response
                .labelled_by(label.id);
            changed = (picked != before).then(|| picked.to_owned());
            return;
        }
        let mut given = told.get(field.key).cloned().unwrap_or_default();
        let edit = egui::TextEdit::singleline(&mut given)
            .password(field.secret)
            .hint_text(field.hint)
            .desired_width(FIELD);
        let edit = ui.add(edit).labelled_by(label.id);
        if style::hover(edit, &help).changed() {
            changed = Some(given);
        }
    });
    changed
}

/// The button that asks the service, once there is something to ask with.
fn check(ui: &mut Ui, wizard: &mut Wizard, stage: Stage, title: &str) {
    let able = wizard.setting_up().is_none() && wizard.stands(stage) != Stands::ToDo;
    let text = format!("Check with {title}");
    let button = match wizard.stands(stage) {
        Stands::Done(_) => style::secondary_button(ui, &text, able),
        _ => style::primary_button(ui, &text, able),
    };
    if button.clicked() {
        // A refusal is shown by the notice it sets.
        let _ = wizard.check_stage(stage);
    }
}

/// What one who takes the money needs to be told for the outputs chosen: each field as the
/// provider itself declares it. What was given for an output no longer chosen is kept, and
/// not shown.
fn provider(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, name: &'static str) {
    let Some(chosen) = wizard.paid(name).map(|paid| paid.provider()) else {
        return;
    };
    let fields = wizard.provider_fields(name);
    // A choice comes first, as the steps go by it.
    let (choices, texts): (Vec<_>, Vec<_>) =
        fields.into_iter().partition(|one| !one.choices.is_empty());
    provider_fields(ui, wizard, dialogs, chosen, &choices);
    let told = wizard.paid(name).map(|paid| paid.settings.0.clone());
    let told = with_choices(&choices, told.unwrap_or_default());
    let uses = wizard.uses_of(name);
    // The app in the store and the developer's account there have stages of their own.
    let on_android = wizard.android_stages().contains(&Stage::Provider(name));
    let guide = chosen.guide().iter().filter(|step| {
        step.is_for(&told) && step.is_for_use(&uses) && !(on_android && step.of_store)
    });
    let guide: Vec<_> = guide.collect();
    let mut all = Steps::default();
    let (mut given, mut is_named) = (Vec::new(), false);
    for step in guide {
        guided(ui, wizard, dialogs, &mut all, step);
        let gives = texts.iter().filter(|one| step.gives == Some(one.key));
        let gives: Vec<_> = gives.copied().collect();
        provider_fields(ui, wizard, dialogs, chosen, &gives);
        given.extend(gives.iter().map(|one| one.key));
        if step.names_account {
            let told = wizard.paid(name).map(|paid| paid.settings.0.clone());
            account(ui, chosen.account(&told.unwrap_or_default()));
            is_named = true;
        }
    }
    style::space_group(ui);
    // The apps' ids are given in a stage of their own, and asked for again only if they differ.
    let is_known = |one: &&&Field| {
        let given = wizard
            .paid(name)
            .and_then(|paid| paid.settings.get(one.key));
        on_android && chosen.app_ids() == Some(one.key) && given == wizard.apps_made().as_ref()
    };
    let left = texts.iter().filter(|one| !given.contains(&one.key));
    let texts: Vec<_> = left.filter(|one| !is_known(one)).copied().collect();
    provider_fields(ui, wizard, dialogs, chosen, &texts);
    let told = wizard.paid(name).map(|paid| paid.settings.0.clone());
    let named = chosen.account(&told.unwrap_or_default());
    if named.is_some() && !is_named {
        account(ui, named);
    }
    if let Some(why) = wizard.shares_store_key(name) {
        style::warning_text(ui, why);
    }
    if !wizard.asks_nothing(name) {
        if on_android && wizard.stands(Stage::Provider(name)) == Stands::Given {
            style::muted(
                ui,
                "Go on without waiting for this: the game can be built before Google lets the \
                 account in, which can take some hours.",
            );
        }
        check(ui, wizard, Stage::Provider(name), chosen.title());
    }
}

/// The account that a key is of, to be copied to where it is let in.
fn account(ui: &mut Ui, account: Option<String>) {
    match account {
        Some(account) => style::copy_line(ui, "Email address", NAMES, &account),
        None => drop(style::muted(
            ui,
            "The email is here once the file is chosen.",
        )),
    }
}

/// Those fields of a provider, and what was given for them.
fn provider_fields(
    ui: &mut Ui,
    wizard: &mut Wizard,
    dialogs: &mut dyn Dialogs,
    chosen: &'static dyn Provider,
    fields: &[&'static Field],
) {
    let name = chosen.name();
    let kept = format!(
        "It is kept {}, never in the project file.",
        wizard.secret_place()
    );
    for one in fields {
        let told = wizard.paid(name).map(|paid| paid.settings.0.clone());
        let told = told.unwrap_or_default();
        if let Some(from_file) = chosen.key_file(one.key) {
            let what = format!("A .{} file", from_file.ending);
            let has = one.given(&told).is_some();
            let file = file_field(ui, one, (from_file.ending, &what), &kept, has, dialogs);
            match file {
                // A refusal is shown by the notice it sets.
                Some(Some(file)) => drop(wizard.give_key_file(name, one.key, &file)),
                Some(None) => wizard.set_provider_field(name, one.key, ""),
                None => {}
            }
        } else if let Some(given) = field(ui, one, &kept, &told) {
            wizard.set_provider_field(name, one.key, &given);
        }
        if chosen.app_ids() == Some(one.key) {
            other_apps(ui, wizard, name, one, &told);
        }
    }
}

/// A field given by a file: the file picked, or `Some(None)` to forget it. Nothing of what is
/// in it is ever shown.
fn file_field(
    ui: &mut Ui,
    field: &Field,
    (ending, what): (&str, &str),
    kept: &str,
    is_given: bool,
    dialogs: &mut dyn Dialogs,
) -> Option<Option<PathBuf>> {
    let mut given = None;
    let help = format!("{} {kept}", field.help);
    style::wanted(ui, !is_given, |ui| {
        style::setting(ui, field.label, NAMES, &help, |ui, _| {
            let choose = match is_given {
                true => style::secondary_button(ui, "Choose another file...", true),
                false => style::primary_button(ui, "Choose the key file...", true),
            };
            if style::hover(choose, &help).clicked() {
                given = dialogs.pick_key_file(field.label, ending).map(Some);
            }
            if is_given {
                style::done_text(ui, "Given");
                if style::ghost_button(ui, "Forget it").clicked() {
                    given = Some(None);
                }
            } else {
                style::muted(ui, what);
            }
        });
    });
    given
}

/// Warns of app ids that are not those of the apps the project makes.
fn other_apps(ui: &mut Ui, wizard: &mut Wizard, name: &str, field: &Field, told: &Settings) {
    let given = told.get(field.key);
    let Some(made) = wizard.apps_made().filter(|made| given != Some(made)) else {
        return;
    };
    ui.horizontal(|ui| {
        let why = format!("The game is made as `{made}`.");
        style::warning_text(ui, &why);
        if style::secondary_button(ui, "Use that", true).clicked() {
            wizard.set_provider_field(name, field.key, &made);
        }
    });
}

/// Putting what is sold in a provider's store.
fn products(ui: &mut Ui, wizard: &mut Wizard, name: &'static str) {
    let Some(chosen) = wizard.paid(name).map(|paid| paid.provider()) else {
        return;
    };
    let title = chosen.title();
    let stage = Stage::Products(name);
    let cannot = wizard.cannot_send(name);
    let able = cannot.is_none() && wizard.setting_up().is_none();
    let help = format!(
        "{title} sells only what is there. This makes what is missing, with a price worked out \
         from Robux for each country, and brings names and descriptions up to date. A price that \
         is there stays, so change it in {title} itself."
    );
    if !wizard.stages().contains(&stage) {
        let text = format!(
            "This puts everything listed in the Purchases step in {title}, with its name and \
             price."
        );
        style::text(ui, &text);
    }
    ui.horizontal(|ui| {
        let text = format!("Send to {title}");
        let button = match wizard.stands(stage) {
            Stands::Done(_) => style::secondary_button(ui, &text, able),
            _ => style::primary_button(ui, &text, able),
        };
        if style::hover(button, &help).clicked() {
            // A refusal is shown by the notice it sets.
            let _ = wizard.send_products(name, Prices::Keep);
        }
        if let Some(why) = &cannot {
            style::muted(ui, why);
        }
    });
    if let Some(store) = wizard.store_used(name) {
        style::muted(ui, store.products);
    }
    style::fold(ui, &format!("Change the prices in {title}"), |ui| {
        let here = match wizard.stages().contains(&stage) {
            true => "below",
            false => "in the Purchases step",
        };
        let why = format!(
            "This sets every price in {title} anew, in every country, from the prices {here}. \
             Players pay the new prices at once, and prices you set there yourself are lost."
        );
        style::warning_text(ui, &why);
        let memory = ui.scope_id().with("prices may change");
        let mut may = ui.data(|data| data.get_temp(memory).unwrap_or(false));
        ui.checkbox(&mut may, "Change what players pay now");
        let reset = style::secondary_button(ui, "Set every price anew", able && may);
        if reset.clicked() {
            // A refusal is shown by the notice it sets.
            let _ = wizard.send_products(name, Prices::Reset);
            may = false;
        }
        ui.data_mut(|data| data.insert_temp(memory, may));
    });
}

/// The developer's own key to a provider's store: how to come by it, its file, and what its
/// account has to be let do.
fn store_key(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs, name: &'static str) {
    let Some((chosen, store)) = wizard.store_of(name) else {
        return;
    };
    let (title, sells) = (chosen.title(), wizard.store_used(name).is_some());
    let text = match sells {
        true => format!(
            "With this key PlaceWright uploads your game to {title} for you, and makes what you \
             sell there. You give it once."
        ),
        false => format!(
            "With this key PlaceWright uploads your game to {title} for you, and every update \
             after it. You give it once."
        ),
    };
    style::text(ui, &text);
    let has = wizard.has_store_key(name);
    let about = if has { "Done" } else { "In Google Cloud" };
    style::part(ui, "Part 1 of 3: Make a key file", about, |ui| {
        let mut show = |ui: &mut Ui| {
            let mut all = Steps::default();
            for step in store.guide {
                guided(ui, wizard, dialogs, &mut all, step);
            }
        };
        if has {
            style::fold(ui, "Show the steps again", show);
        } else {
            style::muted(
                ui,
                "Made one for another game? Skip this, and choose the same file in part 2.",
            );
            show(ui);
        }
    });
    let about = if has { "Done" } else { "Here, in this window" };
    style::part(ui, "Part 2 of 3: Give PlaceWright the file", about, |ui| {
        if !has {
            style::text(
                ui,
                "Choose the file that Google Cloud downloaded in part 1:",
            );
        }
        let kept = format!(
            "It is kept {}, never in the project file.",
            wizard.secret_place()
        );
        let what = (store.file.ending, "The .json file, in your Downloads");
        if let Some(file) = file_field(ui, &store.key, what, &kept, has, dialogs) {
            // A refusal is shown by the notice it sets.
            drop(wizard.give_store_key(name, file.as_deref()));
        }
        if let Some(why) = wizard.shares_store_key(name) {
            style::warning_text(ui, why);
        }
        if has {
            style::warning_text(ui, store.care);
        }
    });
    let about = format!("In {title}");
    style::part(ui, "Part 3 of 3: Give the key permission", &about, |ui| {
        if !has {
            style::muted(ui, "The steps are here once you have chosen the file.");
            return;
        }
        let mut all = Steps::default();
        for step in store.invite {
            guided(ui, wizard, dialogs, &mut all, step);
            if step.names_account {
                account(ui, wizard.store_account(name));
            }
        }
        all.say(ui, "See whether it works:");
        check(ui, wizard, Stage::StoreKey(name), title);
    });
    if !sells && !has {
        let what = "I do without it, and upload every build myself";
        super::android::tick(ui, wizard, &Tick::ByHand, what);
    }
}

/// One step of a guide, with its page as it is for this developer.
fn guided(ui: &mut Ui, wizard: &Wizard, dialogs: &mut dyn Dialogs, all: &mut Steps, step: &Step) {
    all.say(ui, step.say);
    if let Some((name, address)) = step.page {
        // What only the game played alone needs is of its app.
        let app = (step.needed == [Use::Alone]).then_some(App::Alone);
        page(ui, dialogs, name, &wizard.own_page(address, app));
    }
}

/// What was given, with what is chosen by default said too.
fn with_choices(choices: &[&'static Field], mut told: Settings) -> Settings {
    for field in choices {
        if let Some(given) = field.given(&told).map(str::to_owned) {
            told.insert(field.key.to_owned(), given);
        }
    }
    told
}

/// Where the relay runs, and what that needs.
fn host(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let chosen = wizard.project().purchases.relay.host();
    let idle = wizard.setting_up().is_none();
    let help = format!(
        "The single-player game has no server, so a small program of yours, the relay, holds the \
         secret and takes its payments. {} runs it on an account of yours. {}",
        chosen.title(),
        chosen.terms()
    );
    style::setting(ui, "Host", NAMES, &help, |ui, _| {
        let titles: Vec<_> = hosts().iter().map(|one| one.title()).collect();
        let at = hosts().iter().position(|one| one.name() == chosen.name());
        if let Some(at) = style::select(ui, "Host", idle, at.unwrap_or(0), &titles) {
            wizard.set_host(hosts()[at]);
        }
    });
    let chosen = wizard.project().purchases.relay.host();
    let told = wizard.project().purchases.relay.told.0.clone();
    steps(ui, chosen.guide(), &told, dialogs);
    let kept = format!(
        "It is kept {}, never in the project file.",
        wizard.token_place()
    );
    for one in chosen.fields() {
        let told = &wizard.project().purchases.relay.told;
        if let Some(given) = field(ui, one, &kept, told) {
            wizard.set_host_field(one.key, &given);
        }
    }
    check(ui, wizard, Stage::Host, chosen.title());
}

/// Putting the relay there, and what to do if it is lost.
fn relay(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let title = wizard.project().purchases.relay.host().title();
    let there = wizard.project().purchases.relay.at.is_some();
    let help = format!(
        "Saves the project, sends the relay to {title} with its secrets and your prices, and tries \
         it."
    );
    let is_done = matches!(wizard.stands(Stage::Relay), Stands::Done(_));
    let cannot = wizard.cannot_deploy();
    let able = cannot.is_none() && wizard.setting_up().is_none();
    ui.horizontal(|ui| {
        let text = if there { "Deploy again" } else { "Deploy" };
        // Nothing is left to do with one that is as it should be.
        let button = match is_done {
            true => style::secondary_button(ui, text, able),
            false => style::primary_button(ui, text, able),
        };
        if style::hover(button, &help).clicked() {
            super::save_project(wizard, dialogs);
            if wizard.saved_path().is_some() && !wizard.changed() {
                // A refusal is shown by the notice it sets.
                let _ = wizard.deploy();
            }
        }
        if !is_done && wizard.setting_up().is_none() {
            let nothing = style::secondary_button(ui, SELL_NOTHING, true);
            if style::hover(nothing, ALONE_HELP).clicked() {
                wizard.set_sells_alone(false);
            }
        }
        if let Some(why) = &cannot {
            style::muted(ui, why);
        }
    });
    if there {
        style::fold(ui, "If the relay was taken down or lost", |ui| {
            style::muted(
                ui,
                "With a new key, copies of the game that players already have sell nothing until \
                 they are updated.",
            );
            if style::secondary_button(ui, "Make a new key", able).clicked() {
                wizard.renew_relay_key();
            }
        });
        let sells_monthly = !wizard.project().purchases.sales.subscriptions.is_empty();
        if sells_monthly {
            style::fold(
                ui,
                "Before you close the game or take the relay down",
                |ui| {
                    style::muted(
                    ui,
                    "Players who subscribed go on being charged, and can then cancel only with who \
                     takes the payments. Cancel all of theirs first, with this command:",
                );
                    ui.monospace("placewright-cli cancel-subscriptions placewright.toml");
                },
            );
        }
    }
}

/// Fetching what each is called and costs, with how far that is.
fn catalog(ui: &mut Ui, wizard: &mut Wizard, dialogs: &mut dyn Dialogs) {
    let (new, all) = (wizard.sold_to_look_up(false), wizard.sold_to_look_up(true));
    let running = wizard.looking_up();
    steps(ui, CATALOG, &Settings::new(), dialogs);
    super::keys(ui, wizard, running.is_some(), false);
    let help = "The number of the experience itself, and not of its start place.";
    style::setting(ui, "Experience id", NAMES, help, |ui, label| {
        let id = wizard.project().purchases.experience;
        let mut text = id.map(|id| id.to_string()).unwrap_or_default();
        let edit = egui::TextEdit::singleline(&mut text)
            .hint_text("1234567890")
            .desired_width(160.0);
        if ui.add(edit).labelled_by(label.id).changed() {
            let digits: String = text.chars().filter(char::is_ascii_digit).collect();
            let id = placewright_packager::place_ids::check_id(&digits).ok();
            wizard.set_experience(id);
        }
    });
    if running.is_some() || wizard.downloading_icons().is_some() {
        return;
    }
    let able = wizard.project().purchases.experience.is_some();
    let icons = wizard.icons_to_download(true).len();
    // The icons go beside the project's file.
    let mut save = |wizard: &mut Wizard| {
        if wizard.saved_path().is_none() {
            super::save_project(wizard, dialogs);
        }
        wizard.saved_path().is_some()
    };
    ui.horizontal(|ui| {
        if !new.is_empty() {
            let text = format!("Fetch {} {}", new.len(), plural(new.len(), "item", "items"));
            if style::primary_button(ui, &text, able).clicked() {
                save(wizard);
                // A refusal is shown by the notice it sets.
                let _ = wizard.look_up_sold(new.clone());
            }
        }
        if icons > 0 {
            let text = format!("Download {icons} {}", plural(icons, "icon", "icons"));
            if style::secondary_button(ui, &text, true).clicked() && save(wizard) {
                // A refusal is shown by the notice it sets.
                let _ = wizard.download_icons();
            }
        }
        if all.len() > new.len() {
            let again = style::secondary_button(ui, "Fetch all again", able);
            let help = "Those you changed by hand stay as they are.";
            if again.on_hover_text(help).clicked() {
                save(wizard);
                // A refusal is shown by the notice it sets.
                let _ = wizard.look_up_sold(all.clone());
            }
        }
    });
}
