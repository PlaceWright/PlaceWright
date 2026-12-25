//! `AdGui`. No service here has an ad to give, so each shows what Roblox shows then: the
//! `FallbackImage` of the place's own, over the face of its part. One without shows
//! nothing, as the picture Roblox has for that is its own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::value::{UDim, UDim2};
use placewright_core::{DataModel, Error, InstanceId, Listener, Signal, Value};

use crate::instance::set_if_changed;
use crate::runtime::Shared;

const CLASS: &str = "AdGui";

/// Each `AdGui` that has been in `Workspace`, with the interface and the label in it that
/// show its picture.
#[derive(Default)]
pub(crate) struct AdState(RefCell<HashMap<InstanceId, Option<[InstanceId; 2]>>>);

/// Starts listening for each `AdGui` that enters `Workspace`, and takes those in it.
pub(crate) fn watch(shared: &Rc<Shared>) {
    let mut model = shared.model.borrow_mut();
    let Some(workspace) = model.service("Workspace") else {
        return;
    };
    for id in model.descendants(workspace).unwrap_or_default() {
        if model.is_a(id, CLASS) == Ok(true) {
            shared.ads.0.borrow_mut().insert(id, None);
        }
    }
    let weak = Rc::downgrade(shared);
    let arrived: Listener = Rc::new(move |args: &[Value]| {
        let (Some(shared), Some(Value::Instance(Some(id)))) = (weak.upgrade(), args.first()) else {
            return;
        };
        if shared.model.borrow().is_a(*id, CLASS) == Ok(true) {
            shared.ads.0.borrow_mut().entry(*id).or_default();
        }
    });
    let _ = model.connect(workspace, Signal::DescendantAdded, arrived);
}

/// The part and the face an ad is over and its picture, if it is to be seen.
fn seen(model: &DataModel, ad: InstanceId) -> Option<[(&'static str, Value); 3]> {
    let read = model.read(ad);
    let on = read.instance("Adornee");
    let on = on.or_else(|| model.parent(ad).ok().flatten())?;
    let workspace = model.service("Workspace")?;
    let there = |id| model.is_descendant_of(id, workspace) == Ok(true);
    let picture = model.get(ad, "FallbackImageContent").ok()?;
    let has = matches!(&picture, Value::Content(Some(image)) if !image.is_empty())
        || matches!(&picture, Value::Other(_));
    let shows = has
        && read.flag("Enabled", true)
        && model.is_a(on, "BasePart") == Ok(true)
        && there(on)
        && there(ad);
    shows.then(|| {
        [
            ("Adornee", Value::Instance(Some(on))),
            ("Face", model.get(ad, "Face").unwrap_or(Value::Nil)),
            ("ImageContent", picture),
        ]
    })
}

fn make(model: &mut DataModel) -> Result<[InstanceId; 2], Error> {
    let own = model.create_service("CoreGui")?;
    let screen = model.create("SurfaceGui")?;
    // `PixelsPerStud`, so that it is as sharp on a part of any size.
    let sizing = Value::enum_item("SurfaceGuiSizingMode", 1);
    model.set(screen, "SizingMode", sizing)?;
    model.set(screen, "Name", Value::string(CLASS))?;
    let label = model.create("ImageLabel")?;
    let whole = UDim {
        scale: 1.0,
        offset: 0,
    };
    let size = Value::UDim2(UDim2 { x: whole, y: whole });
    model.set(label, "Size", size)?;
    model.set(label, "BackgroundTransparency", Value::Number(1.0))?;
    model.set_parent(label, Some(screen))?;
    model.set_parent(screen, Some(own))?;
    Ok([screen, label])
}

/// Has each ad's picture shown as the ad now is.
pub(super) fn frame(shared: &Shared) {
    let mut ads = shared.ads.0.borrow_mut();
    if ads.is_empty() {
        return;
    }
    let mut model = shared.model.borrow_mut();
    ads.retain(|ad, made| {
        let gone = model.is_destroyed(*ad) != Ok(false);
        let shows = seen(&model, *ad).filter(|_| !gone);
        if let (None, Some(_)) = (*made, &shows) {
            *made = make(&mut model).ok();
        }
        if let Some([screen, label]) = *made {
            if gone {
                let _ = model.destroy(screen);
            } else {
                let is = Value::Bool(shows.is_some());
                set_if_changed(&mut model, screen, "Enabled", is);
            }
            for (name, value) in shows.into_iter().flatten() {
                let to = if name == "ImageContent" {
                    label
                } else {
                    screen
                };
                set_if_changed(&mut model, to, name, value);
            }
        }
        !gone
    });
}
