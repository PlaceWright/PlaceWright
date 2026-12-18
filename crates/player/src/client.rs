//! The client's side of starting a place: the default scripts, the starter
//! containers and the local player's client scripts. This is the one place the
//! window decides that its runtime has a local player.

use placewright_core::InstanceId;
use placewright_script::Runtime;
use placewright_starter::defaults::{self, Wanted};
use placewright_starter::starter;

/// Puts the wanted default scripts into the place, gives the player its starter
/// settings and scripts, and starts its client scripts.
pub fn start(runtime: &Runtime, player: InstanceId, wanted: Wanted) -> Result<(), String> {
    let fail = |error: &dyn std::fmt::Display| format!("cannot start the client: {error}");
    defaults::install(&mut runtime.model().borrow_mut(), wanted).map_err(|error| fail(&error))?;
    starter::attach(runtime.model(), player).map_err(|error| fail(&error))?;
    runtime.start_client_scripts(player);
    Ok(())
}
