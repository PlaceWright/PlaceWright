//! What scripts read of the options and results of the services before anything has set
//! them.

use placewright_core::{ClassDbBuilder, Value};

pub(crate) fn add(builder: &mut ClassDbBuilder) {
    builder
        .add_default("DataStoreOptions", "AllScopes", Value::Bool(false))
        .add_default("DataStoreGetOptions", "UseCache", Value::Bool(true));
}
