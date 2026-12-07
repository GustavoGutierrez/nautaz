//! Spec 027 (D1): `storage` — `localStorage`/`sessionStorage` of one origin of a space and
//! its IndexedDB listing, over the page's DevTools session (`DOMStorage`, `IndexedDB`).
//!
//! Spike (CEF 154): `DOMStorage` only reaches origins with a live frame in the space, so
//! the allowed origins are those of the frame tree. Validation, the sensitive-entry rules
//! and the redacted views are pure in `nautaz-protocol/src/storage.rs`.

use super::devtools::DevTools;
use super::*;
use nautaz_protocol::{
    StorageAction, StorageArea, StorageQuery, storage_get_view, storage_list_view,
    storage_set_secrets,
};

/// IndexedDB listing bounds (names, stores and counts only).
const MAX_INDEXED_DBS: usize = 32;
const MAX_INDEXED_STORES: usize = 64;

/// The `http`/`https` origins of the space's frames, main document first, de-duplicated.
pub(super) fn space_origins(page: &Page) -> Vec<String> {
    let mut origins: Vec<String> = Vec::new();
    for entry in enumerate_frames(page) {
        let Ok(origin) = nautaz_protocol::normalize_storage_origin(&entry.origin) else {
            continue;
        };
        if !origins.contains(&origin) {
            origins.push(origin);
        }
    }
    origins
}

pub(super) fn storage_id(origin: &str, area: StorageArea) -> Value {
    json!({"securityOrigin": origin, "isLocalStorage": area == StorageArea::Local})
}

fn storage_error(error: String) -> CommandError {
    CommandError::new("STORAGE_FAILED", format!("DevTools storage: {error}"))
}

/// Every entry of one area (`DOMStorage.getDOMStorageItems`).
pub(super) fn read_entries(
    devtools: &mut DevTools,
    origin: &str,
    area: StorageArea,
) -> Result<Vec<(String, String)>, CommandError> {
    devtools
        .call("DOMStorage.enable", json!({}))
        .map_err(storage_error)?;
    let reply = devtools
        .call(
            "DOMStorage.getDOMStorageItems",
            json!({"storageId": storage_id(origin, area)}),
        )
        .map_err(storage_error)?;
    Ok(reply["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some((
                entry.get(0)?.as_str()?.to_string(),
                entry.get(1)?.as_str()?.to_string(),
            ))
        })
        .collect())
}

pub(super) fn write_entry(
    devtools: &mut DevTools,
    origin: &str,
    area: StorageArea,
    key: &str,
    value: &str,
) -> Result<(), CommandError> {
    devtools
        .call(
            "DOMStorage.setDOMStorageItem",
            json!({"storageId": storage_id(origin, area), "key": key, "value": value}),
        )
        .map(|_| ())
        .map_err(storage_error)
}

pub(super) fn remove_entry(
    devtools: &mut DevTools,
    origin: &str,
    area: StorageArea,
    key: &str,
) -> Result<(), CommandError> {
    devtools
        .call(
            "DOMStorage.removeDOMStorageItem",
            json!({"storageId": storage_id(origin, area), "key": key}),
        )
        .map(|_| ())
        .map_err(storage_error)
}

fn indexed_db(devtools: &mut DevTools, origin: &str) -> Result<Value, CommandError> {
    devtools
        .call("IndexedDB.enable", json!({}))
        .map_err(storage_error)?;
    let names = devtools
        .call(
            "IndexedDB.requestDatabaseNames",
            json!({"securityOrigin": origin}),
        )
        .map_err(storage_error)?;
    let names: Vec<String> = names["databaseNames"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_string))
        .collect();
    let mut databases = Vec::new();
    for name in names.iter().take(MAX_INDEXED_DBS) {
        let database = devtools
            .call(
                "IndexedDB.requestDatabase",
                json!({"securityOrigin": origin, "databaseName": name}),
            )
            .map_err(storage_error)?;
        let database = &database["databaseWithObjectStores"];
        let all: Vec<&Value> = database["objectStores"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        let mut stores = Vec::new();
        for store in all.iter().take(MAX_INDEXED_STORES) {
            let store_name = store["name"].as_str().unwrap_or_default();
            let count = devtools
                .call(
                    "IndexedDB.getMetadata",
                    json!({"securityOrigin": origin, "databaseName": name, "objectStoreName": store_name}),
                )
                .ok()
                .and_then(|meta| meta["entriesCount"].as_f64())
                .map(|count| count as u64);
            stores.push(json!({
                "name": store_name,
                "count": count,
                "autoIncrement": store["autoIncrement"].as_bool().unwrap_or(false),
                "indexes": store["indexes"].as_array().map_or(0, Vec::len),
            }));
        }
        databases.push(json!({
            "name": name,
            "version": database["version"].as_f64().map(|v| v as u64),
            "stores": stores,
            "storesTruncated": all.len() > MAX_INDEXED_STORES,
        }));
    }
    Ok(json!({
        "origin": origin,
        "databases": databases,
        "total": names.len(),
        "truncated": names.len() > MAX_INDEXED_DBS,
        "values": "never-returned",
    }))
}

impl Engine {
    pub(super) fn execute_storage(&mut self, query: StorageQuery) -> Result<Value, CommandError> {
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
        if query.requires_lease() {
            page.shared
                .lock()
                .unwrap()
                .state
                .check_lease(query.lease.as_deref(), unix_time_ms())?;
        }
        require_live_renderer(page)?;
        let origins = space_origins(page);
        let origin = match query.origin()? {
            Some(origin) => origin,
            None => origins.first().cloned().ok_or_else(|| {
                CommandError::new(
                    "STORAGE_ORIGIN_NOT_LOADED",
                    "the space has no http(s) document yet; navigate first or pass origin",
                )
            })?,
        };
        if !origins.contains(&origin) {
            return Err(CommandError::new(
                "STORAGE_ORIGIN_NOT_LOADED",
                format!(
                    "{origin} has no document in this space; storage reaches the origins of its frames (navigate there first)"
                ),
            )
            .with_details(json!({"origin": origin, "loaded": origins})));
        }
        let area = query.area();
        let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
        let secrets = || page.shared.lock().unwrap().state.secrets.clone();
        match query.action {
            StorageAction::IndexedDb => indexed_db(&mut devtools, &origin),
            StorageAction::List => {
                let entries = read_entries(&mut devtools, &origin, area)?;
                Ok(storage_list_view(
                    &origin,
                    area,
                    &entries,
                    query.cursor(),
                    query.limit(),
                    &secrets(),
                ))
            }
            StorageAction::Get => {
                let entries = read_entries(&mut devtools, &origin, area)?;
                let keys = query.keys.clone().unwrap_or_default();
                Ok(storage_get_view(&origin, area, &entries, &keys, &secrets()))
            }
            StorageAction::Set => {
                let items = query.items.clone().unwrap_or_default();
                // A sensitive value is a tracked secret before it reaches the page.
                {
                    let mut surface = page.shared.lock().unwrap();
                    for value in storage_set_secrets(&items) {
                        surface.state.secrets.remember(value);
                    }
                }
                devtools
                    .call("DOMStorage.enable", json!({}))
                    .map_err(storage_error)?;
                for (key, value) in &items {
                    write_entry(&mut devtools, &origin, area, key, value)?;
                }
                Ok(json!({
                    "origin": origin,
                    "area": area.as_str(),
                    "set": items.len(),
                    "keys": items.keys().collect::<Vec<_>>(),
                }))
            }
            StorageAction::Remove => {
                let entries = read_entries(&mut devtools, &origin, area)?;
                let keys = query.keys.clone().unwrap_or_default();
                let mut removed = 0;
                for key in &keys {
                    if entries.iter().any(|(name, _)| name == key) {
                        removed += 1;
                    }
                    remove_entry(&mut devtools, &origin, area, key)?;
                }
                Ok(json!({"origin": origin, "area": area.as_str(), "removed": removed}))
            }
            StorageAction::Clear => {
                let entries = read_entries(&mut devtools, &origin, area)?;
                devtools
                    .call(
                        "DOMStorage.clear",
                        json!({"storageId": storage_id(&origin, area)}),
                    )
                    .map_err(storage_error)?;
                Ok(json!({"origin": origin, "area": area.as_str(), "cleared": entries.len()}))
            }
        }
    }
}

/// `capabilities.storage`.
pub(super) fn storage_capability() -> Value {
    json!({
        "areas": ["local", "session"],
        "actions": ["list", "get", "set", "remove", "clear", "indexedDb"],
        "origins": "frames-of-the-space",
        "sensitive": "redacted-without-length",
        "maxKeysPerCall": nautaz_protocol::MAX_STORAGE_PAGE,
        "maxValueBytes": nautaz_protocol::MAX_STORAGE_VALUE_BYTES,
        "maxSetBytes": nautaz_protocol::MAX_STORAGE_SET_BYTES,
        "indexedDb": {"values": false, "maxDatabases": MAX_INDEXED_DBS, "maxStores": MAX_INDEXED_STORES},
        "writesLeaseGated": true,
    })
}
