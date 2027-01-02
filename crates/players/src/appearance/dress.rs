//! Putting a `HumanoidDescription` on a character.

use placewright_core::value::asset::reference_to;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value, ValueType};
use placewright_rig::{bundled, Rig, RigShape};

use super::description::{self, of_class, Worn, CLOTHES};
use super::{accessories, body, limits, parts, scale, Appearance, DESCRIPTION, MAKEUP_DECAL};

/// The face our own rig has, and the images of the clothes drawn on it.
const OWN_FACE: &str = "placewright://avatar/face";
const OWN_CLOTHES: &str = "placewright://avatar/";

/// The states whose animation a description may name: its property, and the value in a
/// game's own `Animate` script that holds the animation.
const ANIMATIONS: [(&str, &str); 8] = [
    ("ClimbAnimation", "climb"),
    ("FallAnimation", "fall"),
    ("IdleAnimation", "idle"),
    ("JumpAnimation", "jump"),
    ("MoodAnimation", "mood"),
    ("RunAnimation", "run"),
    ("SwimAnimation", "swim"),
    ("WalkAnimation", "walk"),
];

/// Sets a property that names an image, as text or as content, whichever it is.
pub(super) fn set_image(
    model: &mut DataModel,
    id: InstanceId,
    name: &str,
    image: &str,
) -> Result<(), Error> {
    let class = model.class_name(id)?;
    let info = model.class_db().property(&class, name);
    let value = match info.map(|info| info.value_type.clone()) {
        Some(ValueType::String) => Value::string(image),
        _ => Value::Content(Some(image.into())),
    };
    model.set(id, name, value)
}

/// The first of a tree, itself or under it, of the class.
fn first_of(model: &DataModel, id: InstanceId, class: &str) -> Option<InstanceId> {
    let mut all = vec![id];
    all.extend(model.descendants(id).ok()?);
    all.into_iter()
        .find(|id| model.is_a(*id, class) == Ok(true))
}

impl Appearance {
    /// A copy of the first of that class in the model an asset id stands for.
    fn copy_of(&self, model: &mut DataModel, asset: i64, class: &str) -> Option<InstanceId> {
        let template = self.assets.get(&asset).copied();
        let template = template.filter(|template| model.contains(*template))?;
        let found = first_of(model, template, class)?;
        model.clone_tree(found).ok()
    }

    /// `Humanoid:ApplyDescription`: the character looks as the description says, and its
    /// `Humanoid` keeps a copy. `reset` takes off what was put on it in any other way
    /// too. Gives what could not be done, in words for the developer.
    pub(crate) fn dress(
        &mut self,
        model: &mut DataModel,
        humanoid: InstanceId,
        description: InstanceId,
        reset: bool,
    ) -> Result<Vec<String>, Error> {
        let mut missing = Vec::new();
        self.add_own(model, description)?;
        let kept = model.clone_tree(description)?;
        model.set(kept, "Name", Value::string(DESCRIPTION))?;
        let before = description::applied(model, humanoid);
        if let Some(character) = super::character_of(model, humanoid) {
            self.limbs(model, humanoid, character, kept, &mut missing)?;
            self.clothes(model, character, kept)?;
            self.face(model, character, kept, before)?;
            self.makeup(model, character, kept, &mut missing)?;
            let r15 = model.read(humanoid).item_name("RigType").as_deref() == Some("R15");
            if r15 {
                scale::set_sizes(model, humanoid, description::sizes(model, kept))?;
                limits::mark_all(model, character)?;
            }
            self.accessories(model, humanoid, character, kept, reset, &mut missing)?;
            scale::refresh(model, humanoid)?;
            animations(model, character, kept)?;
        }
        if let Some(before) = before {
            model.destroy(before)?;
        }
        model.set_parent(kept, Some(humanoid))?;
        let told = [Value::Instance(Some(kept))];
        model.fire_named(humanoid, "ApplyDescriptionFinished", &told);
        Ok(missing)
    }

    /// The limbs that are other ones, and the colours of all.
    fn limbs(
        &mut self,
        model: &mut DataModel,
        humanoid: InstanceId,
        character: InstanceId,
        description: InstanceId,
        missing: &mut Vec<String>,
    ) -> Result<(), Error> {
        let limbs = description::limbs(model, description);
        let mut colors = body::colors_of(model, character);
        for ((limb, said), color) in body::LIMBS.iter().zip(limbs).zip(&mut colors) {
            *color = said.color.unwrap_or(*color);
            let source = match said.instance {
                Some(given) if model.contains(given) => model.clone_tree(given).ok(),
                _ if said.asset == 0 => continue,
                _ => {
                    let template = self.assets.get(&said.asset).copied();
                    template.and_then(|template| model.clone_tree(template).ok())
                }
            };
            let Some(source) = source else {
                missing.push(not_in_game(said.asset));
                continue;
            };
            let r15 = model.read(humanoid).item_name("RigType").as_deref() == Some("R15");
            let from = for_rig(model, source, r15);
            let mut found = vec![from];
            found.extend(model.descendants(from)?);
            for part in found {
                let name = model.name(part)?;
                if limb.name == "Head" && model.is_a(part, "DataModelMesh")? {
                    head_mesh(model, character, part)?;
                    continue;
                }
                if limb.parts.contains(&&*name) && model.is_a(part, "BasePart")? {
                    parts::replace(model, humanoid, &name, part)?;
                } else if model.is_a(part, "CharacterMesh")? {
                    model.set_parent(part, Some(character))?;
                }
            }
            // What is left of the asset once its limbs are taken out of it.
            if model.parent(source)?.is_none() {
                model.destroy(source)?;
            }
            for part in body::parts_of(model, character, limb) {
                model.set(part, "Color", Value::Color3(*color))?;
            }
        }
        if limbs.iter().any(|said| said.color.is_some()) {
            body::set_colors(model, character, colors, &mut self.painted)?;
        }
        Ok(())
    }

    fn clothes(
        &mut self,
        model: &mut DataModel,
        character: InstanceId,
        description: InstanceId,
    ) -> Result<(), Error> {
        for (property, class, name, image) in CLOTHES {
            let asset = model.read(description).whole(property, 0);
            let old = model.find_first_child_of_class(character, class)?;
            if asset == 0 {
                if let Some(old) = old {
                    model.destroy(old)?;
                }
                continue;
            }
            // A game's asset may be the clothing, or only the image that is on it.
            let made = self.copy_of(model, asset, class);
            let clothing = match (made, old) {
                (Some(made), old) => {
                    if let Some(old) = old {
                        model.destroy(old)?;
                    }
                    made
                }
                (None, old) => {
                    let clothing = match old {
                        Some(old) => old,
                        None => model.create(class)?,
                    };
                    set_image(model, clothing, image, &reference_to(asset.max(0) as u64))?;
                    clothing
                }
            };
            model.set(clothing, "Name", Value::string(name))?;
            model.set_parent(clothing, Some(character))?;
            if class != "ShirtGraphic" {
                undress(model, character, class == "Pants")?;
            }
        }
        Ok(())
    }

    fn face(
        &mut self,
        model: &mut DataModel,
        character: InstanceId,
        description: InstanceId,
        before: Option<InstanceId>,
    ) -> Result<(), Error> {
        let face = model.read(description).whole("Face", 0);
        let had = before.map_or(0, |before| model.read(before).whole("Face", 0));
        if face == had {
            return Ok(());
        }
        let Some(head) = model.find_first_child(character, "Head")? else {
            return Ok(());
        };
        let mut decals = of_class(model, head, "Decal").into_iter();
        let decal = decals.find(|decal| {
            let name = model.name(*decal);
            name.is_ok_and(|name| name.eq_ignore_ascii_case("face"))
        });
        let decal = match decal {
            Some(decal) => decal,
            None => {
                let decal = model.create("Decal")?;
                model.set(decal, "Name", Value::string("face"))?;
                model.set_parent(decal, Some(head))?;
                decal
            }
        };
        let image = match face {
            0 => OWN_FACE.to_owned(),
            face => match self.copy_of(model, face, "Decal") {
                Some(copy) => {
                    let image = model.read(copy).content("TextureContent");
                    model.destroy(copy)?;
                    image.map_or_else(String::new, |image| image.to_string())
                }
                None => reference_to(face.max(0) as u64),
            },
        };
        set_image(model, decal, "TextureContent", &image)
    }

    /// The make-up: a `Decal` on the head for each piece, one over the other.
    fn makeup(
        &mut self,
        model: &mut DataModel,
        character: InstanceId,
        description: InstanceId,
        missing: &mut Vec<String>,
    ) -> Result<(), Error> {
        let Some(head) = model.find_first_child(character, "Head")? else {
            return Ok(());
        };
        for old in of_class(model, head, "Decal") {
            if &*model.name(old)? == MAKEUP_DECAL {
                model.destroy(old)?;
            }
        }
        for (one, order) in description::makeup(model, description).into_iter().zip(1..) {
            let given = one
                .instance
                .and_then(|given| first_of(model, given, "Decal"));
            let made = match given {
                Some(given) => model.clone_tree(given).ok(),
                None if one.asset == 0 => continue,
                None => self.copy_of(model, one.asset, "Decal"),
            };
            let Some(made) = made else {
                missing.push(not_in_game(one.asset));
                continue;
            };
            model.set(made, "Name", Value::string(MAKEUP_DECAL))?;
            // Over the face, which is at zero.
            model.set(made, "ZIndex", Value::Int(order))?;
            model.set_parent(made, Some(head))?;
        }
        Ok(())
    }

    /// Copies of all that a description has a character wear, in a new `Model`: what its
    /// ids name, and the colours of its limbs.
    pub(crate) fn worn_model(
        &mut self,
        model: &mut DataModel,
        description: InstanceId,
    ) -> Result<InstanceId, Error> {
        self.add_own(model, description)?;
        let holder = model.create("Model")?;
        for (asset, _, _) in description::assets(model, description) {
            let Some(template) = self.assets.get(&asset).copied() else {
                continue;
            };
            for child in model.children(template)? {
                let copy = model.clone_tree(child)?;
                model.set_parent(copy, Some(holder))?;
            }
        }
        // Clothes with an image and no model are made here.
        for (property, class, name, image) in CLOTHES {
            let asset = model.read(description).whole(property, 0);
            if asset > 0 && !self.assets.contains_key(&asset) {
                let made = model.create(class)?;
                model.set(made, "Name", Value::string(name))?;
                set_image(model, made, image, &reference_to(asset as u64))?;
                model.set_parent(made, Some(holder))?;
            }
        }
        let colors = model.create("BodyColors")?;
        for (limb, said) in body::LIMBS
            .iter()
            .zip(description::limbs(model, description))
        {
            if let Some(color) = said.color {
                model.set(
                    colors,
                    &format!("{}Color3", limb.name),
                    Value::Color3(color),
                )?;
            }
        }
        model.set_parent(colors, Some(holder))?;
        Ok(holder)
    }

    fn accessories(
        &mut self,
        model: &mut DataModel,
        humanoid: InstanceId,
        character: InstanceId,
        description: InstanceId,
        reset: bool,
        missing: &mut Vec<String>,
    ) -> Result<(), Error> {
        let old = self.worn.remove(&humanoid).unwrap_or_default();
        let all = accessories::worn_by(model, character);
        for accessory in all {
            if reset || old.contains(&accessory) {
                model.destroy(accessory)?;
            }
        }
        let mut worn = Vec::new();
        for accessory in description::accessories(model, description) {
            let given = accessory
                .source
                .and_then(|source| model.read(source).instance("Instance"));
            let made = match given.and_then(|given| first_of(model, given, "Accoutrement")) {
                Some(given) => model.clone_tree(given).ok(),
                None if accessory.asset == 0 => continue,
                None => self.copy_of(model, accessory.asset, "Accoutrement"),
            };
            let Some(made) = made else {
                missing.push(not_in_game(accessory.asset));
                continue;
            };
            let mut layers = model.descendants(made)?;
            layers.retain(|id| model.is_a(*id, "WrapLayer") == Ok(true));
            if layers.is_empty() {
                adjust(model, made, &accessory)?;
            }
            for layer in &layers {
                lay(model, *layer, &accessory)?;
            }
            accessories::add(model, humanoid, made)?;
            if let Some(source) = accessory.source {
                model.set_unchecked(source, "AppliedInstance", Value::Instance(Some(made)))?;
                model.set(source, "IsLayered", Value::Bool(!layers.is_empty()))?;
            }
            worn.push(made);
        }
        self.worn.insert(humanoid, worn);
        Ok(())
    }
}

/// The part of a limb's asset that is made for a kind of rig: such an asset may hold a
/// folder for each.
fn for_rig(model: &DataModel, source: InstanceId, r15: bool) -> InstanceId {
    let folders: &[&str] = if r15 {
        &["R15ArtistIntent", "R15Fixed", "R15"]
    } else {
        &["R6"]
    };
    let mut all = vec![source];
    all.extend(model.descendants(source).unwrap_or_default());
    let named = |name: &&str| {
        let mut folders = all
            .iter()
            .filter(|id| model.is_a(**id, "Folder") == Ok(true));
        folders.find(|id| model.name(**id).is_ok_and(|own| *own == **name))
    };
    folders.iter().find_map(named).copied().unwrap_or(source)
}

/// Gives the head the mesh a classic head is, in place of the one it has.
fn head_mesh(model: &mut DataModel, character: InstanceId, mesh: InstanceId) -> Result<(), Error> {
    // One within a limb stays with that limb.
    let holder = model.parent(mesh)?;
    if holder.is_some_and(|holder| model.is_a(holder, "BasePart") == Ok(true)) {
        return Ok(());
    }
    let Some(head) = model.find_first_child(character, "Head")? else {
        return Ok(());
    };
    for old in of_class(model, head, "DataModelMesh") {
        model.destroy(old)?;
    }
    model.set_parent(mesh, Some(head))
}

fn not_in_game(asset: i64) -> String {
    format!("the asset {asset} of a HumanoidDescription is not among the game's own models")
}

/// Puts a garment among the others, and as far off them, as its description says.
fn lay(model: &mut DataModel, layer: InstanceId, by: &Worn) -> Result<(), Error> {
    let of_source = |source| model.read(source).whole("Order", 0);
    if let Some(order) = by.order.or(by.source.map(of_source)) {
        model.set(layer, "Order", Value::Int(order))?;
    }
    if let Some(puffiness) = by.puffiness {
        model.set(layer, "Puffiness", Value::Number(puffiness))?;
    }
    Ok(())
}

/// Moves, turns and sizes a rigid accessory as its description says, by the attachments of
/// its handle.
fn adjust(model: &mut DataModel, accessory: InstanceId, by: &Worn) -> Result<(), Error> {
    let Some(handle) = placewright_core::players::handle_of(model, accessory) else {
        return Ok(());
    };
    if by.scale != [1.0; 3] {
        scale::size_part(model, handle, by.scale)?;
    }
    if by.position == [0.0; 3] && by.rotation == [0.0; 3] {
        return Ok(());
    }
    let moved = CFrame::from_euler_xyz(by.rotation).with_position(by.position);
    for attachment in super::attachments::on(model, handle) {
        let at = moved.inverse() * super::attachments::frame(model, attachment);
        model.set(attachment, "CFrame", Value::CFrame(at))?;
    }
    Ok(())
}

/// Takes the clothes that are drawn on our own rig off what a garment covers: a shirt
/// lies on the hips too, and the belt that is drawn there would lie over it.
fn undress(model: &mut DataModel, character: InstanceId, legs: bool) -> Result<(), Error> {
    for part in of_class(model, character, "BasePart") {
        let name = model.name(part)?;
        let low = name.contains("Leg") || name.contains("Foot");
        let covered = low == legs || &*name == "LowerTorso";
        if covered && &*name != "Head" {
            undraw(model, part)?;
        }
    }
    Ok(())
}

/// Takes the clothes that are drawn on our own rig off one part.
pub(super) fn undraw(model: &mut DataModel, part: InstanceId) -> Result<(), Error> {
    for decal in of_class(model, part, "Decal") {
        let image = model.read(decal).content("TextureContent");
        if image.is_some_and(|image| image.starts_with(OWN_CLOTHES)) {
            model.destroy(decal)?;
        }
    }
    Ok(())
}

/// Gives a character of our own rig the colours and the drawn clothes back that it was
/// built with, as a look put on it before may have taken them off.
pub(crate) fn as_new(model: &mut DataModel, rig: &Rig, character: InstanceId) -> Result<(), Error> {
    if let Some(colors) = model.find_first_child_of_class(character, "BodyColors")? {
        model.destroy(colors)?;
    }
    let plain = rig.build(model)?;
    for new in of_class(model, plain, "BasePart") {
        let name = model.name(new)?;
        let Some(part) = model.find_first_child(character, &name)? else {
            continue;
        };
        let color = model.get(new, "Color")?;
        model.set(part, "Color", color)?;
        if &*name == "Head" {
            continue;
        }
        let had = of_class(model, part, "Decal").len();
        for decal in of_class(model, new, "Decal").into_iter().skip(had) {
            model.set_parent(decal, Some(part))?;
        }
    }
    model.destroy(plain)
}

/// Gives the `Animate` script the animations the description names. Our own reads the
/// description too, as a client has it from the server.
fn animations(
    model: &mut DataModel,
    character: InstanceId,
    description: InstanceId,
) -> Result<(), Error> {
    let Some(script) = model.find_first_child(character, "Animate")? else {
        return Ok(());
    };
    for (property, name) in ANIMATIONS {
        let asset = model.read(description).whole(property, 0);
        if asset == 0 {
            continue;
        }
        if let Some(holder) = model.find_first_child(script, name)? {
            for animation in of_class(model, holder, "Animation") {
                let id = reference_to(asset.max(0) as u64);
                set_image(model, animation, "AnimationId", &id)?;
            }
        }
    }
    Ok(())
}

/// `Player:ClearCharacterAppearance`: takes off everything but the colours the limbs
/// show and the face.
pub(crate) fn clear(model: &mut DataModel, character: InstanceId) -> Result<(), Error> {
    for child in model.children(character)? {
        let class = ["Accoutrement", "Clothing", "CharacterAppearance"];
        if class
            .iter()
            .any(|class| model.is_a(child, class) == Ok(true))
        {
            model.destroy(child)?;
        }
    }
    Ok(())
}

/// Gives each limb of our own rig the surface that layered clothing lies on.
fn add_cages(model: &mut DataModel, rig: &Rig, character: InstanceId) -> Result<(), Error> {
    for part in rig.parts.iter().filter(|part| part.name != rig.root) {
        let Some(limb) = model.find_first_child(character, &part.name)? else {
            continue;
        };
        let cage = match part.shape {
            RigShape::Head => bundled::HEAD_CAGE,
            _ => bundled::LIMB_CAGE,
        };
        let wrap = model.create("WrapTarget")?;
        set_image(model, wrap, "CageMeshContent", cage)?;
        model.set_parent(wrap, Some(limb))?;
    }
    Ok(())
}

/// Builds a character that looks as our rig does, of the kind asked for, out of the
/// tree.
pub(crate) fn build(model: &mut DataModel, rig: &Rig, classic: bool) -> Result<InstanceId, Error> {
    if !classic {
        let character = rig.build(model)?;
        super::attachments::add_all(model, character)?;
        add_cages(model, rig, character)?;
        limits::mark_all(model, character)?;
        return Ok(character);
    }
    let rig = placewright_rig::bundled::classic_rig().map_err(|_| Error::StaleInstance)?;
    let character = rig.build(model)?;
    for (name, part, at) in [
        ("HatAttachment", "Head", [0.0, 0.5, 0.0]),
        ("HairAttachment", "Head", [0.0, 0.5, 0.0]),
        ("FaceFrontAttachment", "Head", [0.0, 0.0, -0.5]),
        ("FaceCenterAttachment", "Head", [0.0, 0.0, 0.0]),
        ("NeckAttachment", "Torso", [0.0, 1.0, 0.0]),
        ("BodyFrontAttachment", "Torso", [0.0, 0.0, -0.5]),
        ("BodyBackAttachment", "Torso", [0.0, 0.0, 0.5]),
        ("LeftCollarAttachment", "Torso", [-1.0, 1.0, 0.0]),
        ("RightCollarAttachment", "Torso", [1.0, 1.0, 0.0]),
        ("WaistFrontAttachment", "Torso", [0.0, -1.0, -0.5]),
        ("WaistBackAttachment", "Torso", [0.0, -1.0, 0.5]),
        ("WaistCenterAttachment", "Torso", [0.0, -1.0, 0.0]),
        ("LeftShoulderAttachment", "Left Arm", [0.0, 1.0, 0.0]),
        ("RightShoulderAttachment", "Right Arm", [0.0, 1.0, 0.0]),
        ("LeftGripAttachment", "Left Arm", [0.0, -1.0, 0.0]),
        ("RightGripAttachment", "Right Arm", [0.0, -1.0, 0.0]),
    ] {
        if let Some(part) = model.find_first_child(character, part)? {
            let attachment = model.create("Attachment")?;
            model.set(attachment, "Name", Value::string(name))?;
            let at = Value::CFrame(CFrame::from_position(at));
            model.set(attachment, "CFrame", at)?;
            model.set_parent(attachment, Some(part))?;
        }
    }
    Ok(character)
}
