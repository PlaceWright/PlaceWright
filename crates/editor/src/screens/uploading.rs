//! The window to upload the project's assets to Roblox from: to whom, with which key, and
//! what. All that would be sent is listed in it before the button that sends it.

use egui::{vec2, Button, Margin, RichText, Ui};
use placewright_download::UPLOAD_SCOPES;
use placewright_upload::{counts, Item, State as Stands};

use super::parts;
use super::style::semibold;
use crate::assets::size;
use crate::assets::uploading::{ended_for, Line, Run};
use crate::output::Level;
use crate::state::{Ask, State};
use crate::theme::Use;

const WIDTH: f32 = 560.0;

/// How high the list of files is before it scrolls.
const LIST: f32 = 210.0;

pub fn show(ui: &mut Ui, state: &mut State) {
    if !state.assets.uploading.open {
        return;
    }
    let mut closed = false;
    let screen = ui.ctx().content_rect();
    let window = egui::Window::new("Upload to Roblox")
        .title_bar(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .frame(egui::Frame::window(ui.style()).inner_margin(Margin::same(18)));
    window.show(ui.ctx(), |ui| {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing.y = 6.0;
        // Round what can be ticked, which is else told from the ground by very little.
        let edge = egui::Stroke::new(1.0, state.colour(Use::TextFaint));
        ui.visuals_mut().widgets.inactive.bg_stroke = edge;
        ui.horizontal(|ui| {
            let title = RichText::new("Upload to Roblox").font(semibold(17.0));
            ui.label(title.color(state.colour(Use::TextStrong)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                closed = parts::cross(ui, state, "Close the upload window").clicked();
            });
        });
        let most = (screen.height() - 120.0).max(200.0);
        let all = egui::ScrollArea::vertical()
            .max_height(most)
            .min_scrolled_height(most);
        all.show(ui, |ui| {
            ui.set_width(WIDTH);
            contents(ui, state);
        });
    });
    if closed {
        state.assets.uploading.close();
    }
}

fn contents(ui: &mut Ui, state: &mut State) {
    if state.assets.uploading.is_going() {
        return going(ui, state);
    }
    faint(
        ui,
        state,
        "For a game that is to be on Roblox too. The files keep their paths in the project, \
             and an exported place has the ids in their place.",
    );
    if !state.assets.uploading.has_means() {
        faint(
            ui,
            state,
            "Nothing can be sent from a window that nobody sees.",
        );
    }
    ended(ui, state);
    owner(ui, state);
    key(ui, state);
    files(ui, state);
    export(ui, state);
}

fn faint(ui: &mut Ui, state: &State, words: &str) {
    ui.label(RichText::new(words).color(state.colour(Use::TextFaint)));
}

fn heading(ui: &mut Ui, state: &State, words: &str) {
    ui.add_space(4.0);
    let words = RichText::new(words).font(semibold(13.0));
    ui.label(words.color(state.colour(Use::TextStrong)));
}

/// How it goes, and a button to stop it.
fn going(ui: &mut Ui, state: &mut State) {
    let Some(run) = &state.assets.uploading.run else {
        return;
    };
    let Run {
        to,
        project,
        count,
        uploaded,
        sending,
        stopping,
        ..
    } = run;
    ui.label(format!("Uploading the assets of {project} to {to}"));
    let share = *uploaded as f32 / (*count).max(1) as f32;
    let words = format!("{uploaded} of {count} uploaded");
    ui.add(egui::ProgressBar::new(share.min(1.0)).text(words));
    let words = match (stopping, sending) {
        (true, _) => "Stopping once what is being sent is there\u{2026}".to_owned(),
        (_, Some(file)) => format!("Sending {file}"),
        _ => "Waiting for Roblox\u{2026}".to_owned(),
    };
    faint(ui, state, &words);
    let stop = Button::new("Stop").min_size(vec2(90.0, 28.0));
    if ui.add_enabled(!*stopping, stop).clicked() {
        state.assets.uploading.stop();
    }
}

/// How the last one ended.
fn ended(ui: &mut Ui, state: &State) {
    let Some(run) = &state.assets.uploading.run else {
        return;
    };
    let Some(ended) = &run.ended else {
        return;
    };
    let (words, colour, more) = match ended {
        Ok(summary) => {
            let there = summary.uploaded.len();
            let words = match there {
                1 => format!("1 file of {} was uploaded to {}", run.project, run.to),
                there => format!(
                    "{there} files of {} were uploaded to {}",
                    run.project, run.to
                ),
            };
            let colour = match summary.is_whole() {
                true => Use::Text,
                false => Use::Warning,
            };
            (words, colour, ended_for(summary))
        }
        Err(why) => (format!("Not uploaded: {why}"), Use::Error, Vec::new()),
    };
    ui.label(RichText::new(words).color(state.colour(colour)));
    if !more.is_empty() {
        let list = egui::ScrollArea::vertical()
            .id_salt("ended")
            .max_height(90.0);
        list.show(ui, |ui| {
            for line in &more {
                faint(ui, state, line);
            }
        });
    }
}

fn owner(ui: &mut Ui, state: &mut State) {
    heading(ui, state, "Who is to own them");
    ui.horizontal(|ui| {
        let uploading = &mut state.assets.uploading;
        ui.radio_value(&mut uploading.group, false, "A user");
        ui.radio_value(&mut uploading.group, true, "A group");
        let mut id = uploading.owner.clone().unwrap_or_default();
        let box_ = egui::TextEdit::singleline(&mut id)
            .hint_text("Its id, a number")
            .desired_width(150.0);
        let typed = ui.add(box_);
        typed.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "The owner's id")
        });
        if typed.changed() {
            uploading.owner = Some(id);
        }
        faint(ui, state, "The number in the address of their page");
    });
}

fn key(ui: &mut Ui, state: &mut State) {
    heading(ui, state, "API key");
    let kept = match &state.assets.uploading.keys {
        None => return faint(ui, state, "Looking for one that is kept\u{2026}"),
        Some(Err(why)) => {
            ui.label(RichText::new(why).color(state.colour(Use::Error)));
            None
        }
        Some(Ok((keys, place))) => {
            let keys = keys.iter().map(|key| (key.name.clone(), key.key.hint()));
            Some((keys.collect::<Vec<_>>(), place.clone()))
        }
    };
    let (keys, place) = kept.unwrap_or_default();
    for (name, hint) in &keys {
        ui.horizontal(|ui| {
            ui.label(format!("{name} ({hint})"));
            if parts::cross(ui, state, &format!("Forget {name}")).clicked() {
                state.assets.uploading.forget_key(name);
            }
        });
    }
    let give = |ui: &mut Ui, state: &mut State| {
        ui.horizontal(|ui| {
            let uploading = &mut state.assets.uploading;
            let name = egui::TextEdit::singleline(&mut uploading.name).desired_width(130.0);
            ui.add(name).widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, "The key's name")
            });
            let key = egui::TextEdit::singleline(&mut uploading.typed)
                .password(true)
                .hint_text("Paste the key")
                .desired_width(250.0);
            ui.add(key).widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::PasswordInput, true, "Paste the key")
            });
            if ui.button("Keep the key").clicked() {
                uploading.keep_key();
            }
        });
        if let Some(why) = &state.assets.uploading.refused {
            ui.label(RichText::new(why).color(state.colour(Use::Error)));
        }
        let scopes = UPLOAD_SCOPES.join(" and ");
        let words = format!(
            "A key of your own account, with {scopes}. It is kept {place}, which the wizard \
             shares, and is sent to Roblox and nowhere else. It is in no file of the project."
        );
        faint(ui, state, &words);
    };
    match keys.is_empty() {
        true => give(ui, state),
        false => {
            ui.collapsing("Another key", |ui| give(ui, state));
        }
    }
}

/// What a file is sent as, in words.
fn sends(item: &Item) -> String {
    let mut words = match &item.sends {
        Ok(sends) => {
            let mut words = format!("{}, {}", sends.kind.name(), size(sends.size));
            if let Some(from) = &sends.from {
                words.push_str(&format!(", sent as {from}"));
            }
            if sends.converted {
                words.push_str(", made a PNG");
            }
            words
        }
        Err(_) => String::new(),
    };
    if item.state != Stands::NotUploaded {
        if !words.is_empty() {
            words.push_str(": ");
        }
        words.push_str(&item.state.to_string());
    }
    words
}

fn files(ui: &mut Ui, state: &mut State) {
    heading(ui, state, "What is sent");
    if state.assets.uploading.to().is_none() {
        return faint(ui, state, "Say who is to own them first.");
    }
    let Some((to, items)) = state.assets.stands() else {
        return faint(ui, state, "Looking at the files\u{2026}");
    };
    if !state.assets.looked.with_uses {
        return faint(ui, state, "Looking for what the game uses\u{2026}");
    }
    let there = Stands::Uploaded { reviewing: false };
    let there = items.iter().filter(|item| item.state == there).count();
    let lines = state.assets.lines();
    let ticked = lines.iter().filter(
        |(_, line)| matches!(line, Line::Sends { ticked } | Line::Unsure { ticked } if *ticked),
    );
    let limits = counts(ticked.clone().map(|(at, _)| &items[*at]));
    let count = ticked.count();
    // What was sent before is asked after with nothing ticked.
    let asks = count > 0
        || lines.iter().any(|(at, line)| match line {
            Line::AskedAfter => true,
            Line::Unsure { .. } => state.assets.known(&items[*at].file).is_some(),
            _ => false,
        });
    let list = egui::ScrollArea::vertical()
        .id_salt("files")
        .max_height(LIST)
        .auto_shrink([false, true]);
    let high = ui.spacing().interact_size.y;
    list.show_rows(ui, high, lines.len(), |ui, shown| {
        for (at, line) in &lines[shown] {
            // Those in sight alone are copied, as there may be thousands.
            let item = state.assets.stands().map(|(_, items)| items[*at].clone());
            if let Some(item) = item {
                file(ui, state, &item, line);
            }
        }
    });
    match there {
        0 => {}
        1 => faint(ui, state, "1 file is there as it is here, and is not sent."),
        there => {
            let words = format!("{there} files are there as they are here, and are not sent.");
            faint(ui, state, &words);
        }
    }
    for line in limits {
        faint(ui, state, &format!("{line}."));
    }
    if count > 0 {
        faint(
            ui,
            state,
            "One that costs Robux is not agreed to, and fails.",
        );
    }
    let keys = state.assets.uploading.keys.as_ref();
    let has_key = keys.is_some_and(|keys| keys.as_ref().is_ok_and(|(keys, _)| !keys.is_empty()));
    let name = match count {
        0 if asks => "Ask after what was sent".to_owned(),
        0 => "Nothing to upload".to_owned(),
        1 => format!("Upload 1 file to {to}"),
        count => format!("Upload {count} files to {to}"),
    };
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        let can = asks && has_key && state.assets.uploading.has_means();
        let words = RichText::new(name)
            .font(semibold(13.0))
            .color(state.colour(Use::TextOnAccent));
        let button = Button::new(words)
            .fill(state.colour(Use::Accent))
            .min_size(vec2(180.0, 28.0));
        if ui.add_enabled(can, button).clicked() {
            state.upload();
        }
        if asks && !has_key {
            faint(ui, state, "A key is needed first");
        }
    });
}

fn file(ui: &mut Ui, state: &mut State, item: &Item, line: &Line) {
    ui.horizontal(|ui| {
        let about = sends(item);
        match line {
            Line::Sends { ticked } | Line::Unsure { ticked } => {
                let mut now = *ticked;
                if ui.checkbox(&mut now, &item.file).changed() {
                    let ticks = &mut state.assets.uploading.ticked;
                    ticks.insert(item.file.clone(), now);
                }
            }
            Line::AskedAfter | Line::Not => drop(ui.label(&item.file)),
        }
        if *line == (Line::Unsure { ticked: false }) {
            let id = state.assets.uploading.known.entry(item.file.clone());
            let id = egui::TextEdit::singleline(id.or_default())
                .hint_text("Its id, if it is there")
                .desired_width(130.0);
            let name = format!("The id of {}", item.file);
            ui.add(id)
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &name));
        }
        let colour = match &item.state {
            Stands::Refused(_) | Stands::NotTaken(_) | Stands::MayHaveArrived => Use::Warning,
            _ => Use::TextFaint,
        };
        let words = RichText::new(&about).color(state.colour(colour));
        ui.add(egui::Label::new(words).truncate())
            .on_hover_text(about);
    });
}

fn export(ui: &mut Ui, state: &mut State) {
    let document = state.document.as_ref();
    let Some(document) = document.filter(|it| it.game().is_some() && !it.can_be_brought_in())
    else {
        return;
    };
    let name = document.name();
    heading(ui, state, "The place with the ids in it");
    ui.horizontal(|ui| {
        if ui.button("Export the place\u{2026}").clicked() {
            state.ask(Ask::ChooseExport(name));
        }
        faint(
            ui,
            state,
            "A place file to open in Studio and publish from there.",
        );
    });
    if let Some((level, words)) = &state.assets.uploading.exported {
        let colour = match level {
            Level::Plain => Use::Text,
            Level::Warning => Use::Warning,
            Level::Error => Use::Error,
        };
        ui.label(RichText::new(words).color(state.colour(colour)));
    }
}
