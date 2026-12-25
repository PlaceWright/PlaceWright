//! What a game's own pack answers by asset id: models, and what is known of an asset, a
//! bundle or a place. The host brings both; nothing here is fetched from a platform.
//!
//! The design is in `.claude/docs/design/game-models.md`.

pub(crate) mod details;
mod insert;
pub(crate) mod models;

use crate::runtime::services::ServiceMethod;

pub(crate) const METHODS: [&[ServiceMethod]; 2] = [insert::METHODS, details::METHODS];

/// The state of all this in one runtime.
#[derive(Default)]
pub(crate) struct AssetState {
    pub(crate) models: models::ModelState,
    pub(crate) details: details::DetailState,
}
