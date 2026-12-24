//! A face that stands still: `HumanoidDescription.StaticFacialAnimation`.

use placewright_core::value::asset::reference_to;

use super::*;

/// What moves the controls of the face of a rig: every track, or for a character whose
/// description has the face stand still, its mood animation alone.
pub(super) fn numbers(
    model: &DataModel,
    rig: InstanceId,
    player: &Player,
) -> BTreeMap<Rc<str>, f64> {
    let numbers = player.mixer.numbers();
    if numbers.is_empty() {
        return numbers;
    }
    let Some(mood) = still_mood(model, rig) else {
        return numbers;
    };
    let is_mood = |id: TrackId| {
        let mut handles = player.handles.iter();
        let own = handles.find(|handle| handle.id == id);
        own.is_some_and(|handle| canonical(&id_of(model, handle.instance)) == mood)
    };
    player.mixer.numbers_of(is_mood)
}

/// The name of the mood animation of a character whose face stands still.
fn still_mood(model: &DataModel, rig: InstanceId) -> Option<String> {
    let child = |of, class| model.find_first_child_of_class(of, class).ok()?;
    let description = model.read(child(child(rig, HUMANOID)?, "HumanoidDescription")?);
    let mood = description.whole("MoodAnimation", 0);
    let still = description.flag("StaticFacialAnimation", false);
    still.then(|| reference_to(mood.max(0) as u64))
}
