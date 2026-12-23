//! Accessories: what a character wears, held by a weld between its `Handle` and the
//! limb that has an attachment of the same name.

use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};

use super::{attachments, humanoid_of};
use crate::tools::HANDLE;

/// The class of everything worn; an `Accessory` is one, and so is the older `Hat`.
const WORN: &str = "Accoutrement";

/// The name of the weld that holds one.
pub const WELD: &str = "AccessoryWeld";

/// The classes that can be worn.
const CLASSES: [&str; 3] = ["Accessory", "Hat", WORN];

/// Where an accessory hangs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hanging {
    pub(crate) handle: InstanceId,
    pub(crate) limb: InstanceId,
    /// The place seen from the handle, and seen from the limb.
    pub(crate) on_handle: CFrame,
    pub(crate) on_limb: CFrame,
}

/// What the character wears.
pub(crate) fn worn_by(model: &DataModel, character: InstanceId) -> Vec<InstanceId> {
    let mut worn = model.children(character).unwrap_or_default();
    worn.retain(|id| model.is_a(*id, WORN) == Ok(true));
    worn
}

/// The part of an accessory that is held.
pub(crate) fn handle_of(model: &DataModel, accessory: InstanceId) -> Option<InstanceId> {
    let handle = model.find_first_child(accessory, HANDLE).ok()??;
    (model.is_a(handle, "BasePart") == Ok(true)).then_some(handle)
}

/// Where on the character the accessory belongs: at the first attachment of its handle
/// that a limb has too, or, for one with no attachment, on the head where its
/// `AttachmentPoint` says.
fn place_of(model: &DataModel, character: InstanceId, accessory: InstanceId) -> Option<Hanging> {
    let handle = handle_of(model, accessory)?;
    let own = attachments::on(model, handle);
    let mut limbs = model.children(character).ok()?;
    limbs.retain(|id| model.is_a(*id, "BasePart") == Ok(true));
    for attachment in &own {
        let name = model.name(*attachment).ok()?;
        for limb in &limbs {
            let Ok(Some(same)) = model.find_first_child(*limb, &name) else {
                continue;
            };
            if model.is_a(same, "Attachment") == Ok(true) {
                return Some(Hanging {
                    handle,
                    limb: *limb,
                    on_handle: attachments::frame(model, *attachment),
                    on_limb: attachments::frame(model, same),
                });
            }
        }
    }
    if !own.is_empty() {
        return None;
    }
    let head = model.find_first_child(character, "Head").ok()??;
    let top = model.read(head).vector("Size").map_or(0.5, |s| s[1] / 2.0);
    let read = model.read(accessory);
    Some(Hanging {
        handle,
        limb: head,
        on_handle: read.cframe("AttachmentPoint").unwrap_or(CFrame::IDENTITY),
        on_limb: CFrame::from_position([0.0, top, 0.0]),
    })
}

/// The weld that holds an accessory, if one does.
pub(crate) fn weld_of(model: &DataModel, accessory: InstanceId) -> Option<InstanceId> {
    let weld = model.find_first_child(handle_of(model, accessory)?, WELD);
    weld.ok().flatten()
}

/// Hangs the accessory where it belongs, moving the weld that holds it if there is one.
/// Says where that is; `None` if the character has no place for it.
pub(crate) fn hang(
    model: &mut DataModel,
    character: InstanceId,
    accessory: InstanceId,
) -> Result<Option<Hanging>, Error> {
    let Some(place) = place_of(model, character, accessory) else {
        return Ok(None);
    };
    let old = weld_of(model, accessory);
    let weld = match old {
        Some(weld) => weld,
        None => model.create("Weld")?,
    };
    for (name, value) in [
        ("Name", Value::string(WELD)),
        ("Part0", Value::Instance(Some(place.handle))),
        ("Part1", Value::Instance(Some(place.limb))),
        ("C0", Value::CFrame(place.on_handle)),
        ("C1", Value::CFrame(place.on_limb)),
    ] {
        model.set(weld, name, value)?;
    }
    if let Some(limb) = model.read(place.limb).cframe("CFrame") {
        let at = limb * place.on_limb * place.on_handle.inverse();
        model.set(place.handle, "CFrame", Value::CFrame(at))?;
    }
    if old.is_none() {
        // What is worn neither weighs its wearer down nor bumps into things.
        model.set(place.handle, "CanCollide", Value::Bool(false))?;
        model.set(place.handle, "Massless", Value::Bool(true))?;
        model.set_parent(weld, Some(place.handle))?;
    }
    Ok(Some(place))
}

/// Hangs each accessory that came to a character, and lets go of each that left one.
pub(crate) fn refresh(model: &mut DataModel) {
    let mut all = Vec::new();
    for class in CLASSES {
        all.extend(model.instances_of(class));
    }
    for accessory in all {
        let Ok(Some(holder)) = model.parent(accessory) else {
            continue;
        };
        let wearer = humanoid_of(model, holder).map(|_| holder);
        match (weld_of(model, accessory), wearer) {
            (None, Some(wearer)) => {
                let _ = hang(model, wearer, accessory);
            }
            (Some(weld), None) => {
                let _ = model.destroy(weld);
            }
            _ => {}
        }
    }
}

/// `Humanoid:AddAccessory`.
pub(crate) fn add(
    model: &mut DataModel,
    humanoid: InstanceId,
    accessory: InstanceId,
) -> Result<(), Error> {
    debug_assert_eq!(model.is_a(humanoid, HUMANOID), Ok(true));
    let Some(character) = model.parent(humanoid)? else {
        return Ok(());
    };
    model.set_parent(accessory, Some(character))?;
    hang(model, character, accessory)?;
    Ok(())
}
