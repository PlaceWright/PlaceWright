//! What scripts read of the options and results of the services before anything has set
//! them.

use placewright_core::value::{Font, FontStyle};
use placewright_core::{ClassDbBuilder, Value};

pub(crate) fn add(builder: &mut ClassDbBuilder) {
    let font = Font {
        family: "rbxasset://fonts/families/SourceSansPro.json".into(),
        weight: 400,
        style: FontStyle::Normal,
    };
    builder
        .add_default("BaseCoreGuiConfiguration", "Enabled", Value::Bool(true))
        .add_default("CapturesViewConfiguration", "Open", Value::Bool(false))
        .add_default("PlayerListConfiguration", "Open", Value::Bool(true))
        .add_default("SelfViewConfiguration", "Open", Value::Bool(false))
        .add_default("VRService", "VREnabled", Value::Bool(false))
        .add_default("ContentProvider", "BaseUrl", Value::string(""))
        .add_default("ContentProvider", "RequestQueueSize", Value::Int(0))
        .add_default("DataStoreOptions", "AllScopes", Value::Bool(false))
        .add_default("DataStoreGetOptions", "UseCache", Value::Bool(true))
        .add_default("GetTextBoundsParams", "Font", Value::Font(font))
        .add_default("GetTextBoundsParams", "RichText", Value::Bool(false))
        .add_default("GetTextBoundsParams", "Size", Value::Number(20.0))
        .add_default("GetTextBoundsParams", "Text", Value::string(""))
        .add_default("GetTextBoundsParams", "Width", Value::Number(0.0))
        .add_default("Translator", "LocaleId", Value::string("en-us"))
        .add_default(
            "LocalizationService",
            "RobloxLocaleId",
            Value::string("en-us"),
        )
        .add_default(
            "LocalizationService",
            "SystemLocaleId",
            Value::string("en-us"),
        );
}
