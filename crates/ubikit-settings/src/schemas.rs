// SPDX-License-Identifier: GPL-3.0-or-later

/// Opens an installed GSettings schema; `None` instead of aborting when it is missing.
pub fn open(schema_id: &str) -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(schema_id, true)?;
    Some(gio::Settings::new_full(
        &schema,
        None::<&gio::SettingsBackend>,
        None,
    ))
}
