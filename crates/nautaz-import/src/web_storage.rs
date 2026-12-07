//! Spec 040: read `localStorage` and `sessionStorage` of a Chromium profile.
//!
//! Both live in LevelDB (`<profile>/Local Storage/leveldb`, `<profile>/Session Storage`).
//! The store is copied to a private 0700 directory first (without `LOCK`, so a running
//! browser never blocks the read and the profile is never touched), opened there with
//! `rusty-leveldb` (which replays the `.log` write-ahead log, so recent writes are seen)
//! and removed. Formats, verified against Chromium `components/services/storage/
//! dom_storage/leveldb/{local,session}_storage_leveldb.{h,cc}` and Blink
//! `cached_storage_area.cc`:
//!
//! - localStorage: `VERSION`, `META:<storage key>` and `METAACCESS:<storage key>`
//!   (metadata, skipped) and `_<storage key>\x00<key>` → value. First-party storage keys
//!   are the serialized origin without a trailing slash (`StorageKey::
//!   SerializeForLocalStorage`); partitioned ones carry `^` fields and are skipped. Keys and
//!   values start with a format byte: `0` UTF-16LE, `1` Latin-1.
//! - sessionStorage: `version`, `next-map-id`, `namespace-<36-char id>-<storage key>` →
//!   map id (ASCII decimal) and `map-<map id>-<key>` → value. The storage key is
//!   `StorageKey::Serialize` (origin with a trailing slash). Keys are UTF-8 and values
//!   UTF-16LE, without a format byte. One origin may have one namespace per tab: keys are
//!   united, and a key whose namespaces disagree is skipped as `conflicting`.

use nautaz_protocol::{
    CommandError, DecodedWebStorage, SKIP_CONFLICTING, SKIP_INVALID, SKIP_PARTITIONED,
    SKIP_UNSUPPORTED_ORIGIN, StorageArea, WebStorageItem, WebStorageOrigin,
    normalize_storage_origin,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// One raw LevelDB key/value.
pub type Entry = (Vec<u8>, Vec<u8>);

/// Length of a session storage namespace id (`kSessionStorageNamespaceIdLength`).
const NAMESPACE_ID_LEN: usize = 36;

/// The LevelDB directory of `area` inside a profile.
pub fn store_dir(profile_dir: &Path, area: StorageArea) -> PathBuf {
    match area {
        StorageArea::Local => profile_dir.join("Local Storage").join("leveldb"),
        StorageArea::Session => profile_dir.join("Session Storage"),
    }
}

fn count(skipped: &mut BTreeMap<String, u32>, reason: &str, n: usize) {
    if n > 0 {
        *skipped.entry(reason.to_string()).or_default() += n as u32;
    }
}

fn utf16le(bytes: &[u8]) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16(&units).ok()
}

/// A localStorage key or value: format byte, then UTF-16LE (`0`) or Latin-1 (`1`).
fn prefixed_string(bytes: &[u8]) -> Option<String> {
    let (format, payload) = bytes.split_first()?;
    match format {
        0 => utf16le(payload),
        1 => Some(payload.iter().map(|&byte| char::from(byte)).collect()),
        _ => None,
    }
}

enum StorageKeyKind {
    Origin(String),
    Partitioned,
    Unsupported,
    Invalid,
}

/// Classify a serialized storage key. `trailing_slash` is the sessionStorage form.
fn classify_storage_key(raw: &[u8], trailing_slash: bool) -> StorageKeyKind {
    let Ok(text) = std::str::from_utf8(raw) else {
        return StorageKeyKind::Invalid;
    };
    if text.contains('^') {
        return StorageKeyKind::Partitioned;
    }
    let origin = if trailing_slash {
        match text.strip_suffix('/') {
            Some(origin) => origin,
            None => return StorageKeyKind::Invalid,
        }
    } else {
        text
    };
    if !(origin.starts_with("http://") || origin.starts_with("https://")) {
        return if origin.contains("://") {
            StorageKeyKind::Unsupported
        } else {
            StorageKeyKind::Invalid
        };
    }
    match normalize_storage_origin(origin) {
        Ok(normalized) if normalized == origin => StorageKeyKind::Origin(normalized),
        _ => StorageKeyKind::Invalid,
    }
}

fn into_origins(map: BTreeMap<String, BTreeMap<String, String>>) -> Vec<WebStorageOrigin> {
    map.into_iter()
        .map(|(origin, items)| WebStorageOrigin {
            origin,
            items: items
                .into_iter()
                .map(|(key, value)| WebStorageItem { key, value })
                .collect(),
        })
        .collect()
}

/// Decode the entries of a `Local Storage/leveldb` database.
pub fn decode_local_storage(
    entries: impl IntoIterator<Item = (Vec<u8>, Vec<u8>)>,
) -> DecodedWebStorage {
    let mut skipped = BTreeMap::new();
    let mut origins: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (key, value) in entries {
        let Some(rest) = key.strip_prefix(b"_") else {
            // `VERSION`, `META:`, `METAACCESS:` and anything unknown.
            continue;
        };
        let Some(separator) = rest.iter().position(|&byte| byte == 0) else {
            count(&mut skipped, SKIP_INVALID, 1);
            continue;
        };
        let (storage_key, script_key) = (&rest[..separator], &rest[separator + 1..]);
        let origin = match classify_storage_key(storage_key, false) {
            StorageKeyKind::Origin(origin) => origin,
            StorageKeyKind::Partitioned => {
                count(&mut skipped, SKIP_PARTITIONED, 1);
                continue;
            }
            StorageKeyKind::Unsupported => {
                count(&mut skipped, SKIP_UNSUPPORTED_ORIGIN, 1);
                continue;
            }
            StorageKeyKind::Invalid => {
                count(&mut skipped, SKIP_INVALID, 1);
                continue;
            }
        };
        match (prefixed_string(script_key), prefixed_string(&value)) {
            (Some(key), Some(value)) => {
                origins.entry(origin).or_default().insert(key, value);
            }
            _ => count(&mut skipped, SKIP_INVALID, 1),
        }
    }
    DecodedWebStorage {
        origins: into_origins(origins),
        skipped,
        present: true,
    }
}

/// Decode the entries of a `Session Storage` database (every namespace).
pub fn decode_session_storage(
    entries: impl IntoIterator<Item = (Vec<u8>, Vec<u8>)>,
) -> DecodedWebStorage {
    let mut skipped = BTreeMap::new();
    // map id → its items (decoded) and how many raw entries failed to decode.
    let mut maps: BTreeMap<i64, (BTreeMap<String, String>, usize)> = BTreeMap::new();
    // origin → map ids of its namespaces.
    let mut origin_maps: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    let mut other_maps: Vec<(&'static str, i64)> = Vec::new();
    let mut bad_namespaces = 0usize;
    for (key, value) in entries {
        if let Some(rest) = key.strip_prefix(b"namespace-") {
            let map_id = std::str::from_utf8(&value)
                .ok()
                .and_then(|text| text.parse::<i64>().ok());
            let storage_key = (rest.len() > NAMESPACE_ID_LEN && rest[NAMESPACE_ID_LEN] == b'-')
                .then(|| &rest[NAMESPACE_ID_LEN + 1..]);
            let (Some(map_id), Some(storage_key)) = (map_id, storage_key) else {
                bad_namespaces += 1;
                continue;
            };
            match classify_storage_key(storage_key, true) {
                StorageKeyKind::Origin(origin) => {
                    origin_maps.entry(origin).or_default().insert(map_id);
                }
                StorageKeyKind::Partitioned => other_maps.push((SKIP_PARTITIONED, map_id)),
                StorageKeyKind::Unsupported => other_maps.push((SKIP_UNSUPPORTED_ORIGIN, map_id)),
                StorageKeyKind::Invalid => other_maps.push((SKIP_INVALID, map_id)),
            }
        } else if let Some(rest) = key.strip_prefix(b"map-") {
            let Some(dash) = rest.iter().position(|&byte| byte == b'-') else {
                continue;
            };
            let Some(map_id) = std::str::from_utf8(&rest[..dash])
                .ok()
                .and_then(|text| text.parse::<i64>().ok())
            else {
                continue;
            };
            let entry = maps.entry(map_id).or_default();
            match (std::str::from_utf8(&rest[dash + 1..]), utf16le(&value)) {
                (Ok(script_key), Some(value)) => {
                    entry.0.insert(script_key.to_string(), value);
                }
                _ => entry.1 += 1,
            }
        }
        // `version`, `next-map-id` and anything unknown are not data.
    }
    count(&mut skipped, SKIP_INVALID, bad_namespaces);
    for (reason, map_id) in other_maps {
        if let Some((items, bad)) = maps.get(&map_id) {
            count(&mut skipped, reason, items.len() + bad);
        }
    }
    let mut origins: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (origin, map_ids) in origin_maps {
        // key → every value its namespaces hold.
        let mut seen: BTreeMap<&String, BTreeSet<&String>> = BTreeMap::new();
        for map_id in &map_ids {
            if let Some((items, bad)) = maps.get(map_id) {
                count(&mut skipped, SKIP_INVALID, *bad);
                for (key, value) in items {
                    seen.entry(key).or_default().insert(value);
                }
            }
        }
        let mut united = BTreeMap::new();
        for (key, values) in seen {
            if values.len() == 1 {
                let value = values.into_iter().next().expect("one value");
                united.insert(key.clone(), value.clone());
            } else {
                count(&mut skipped, SKIP_CONFLICTING, 1);
            }
        }
        if !united.is_empty() {
            origins.insert(origin, united);
        }
    }
    DecodedWebStorage {
        origins: into_origins(origins),
        skipped,
        present: true,
    }
}

fn unreadable(profile_dir: &Path, area: StorageArea, why: impl std::fmt::Display) -> CommandError {
    let store = match area {
        StorageArea::Local => "localStorage",
        StorageArea::Session => "sessionStorage",
    };
    CommandError::new(
        "STORAGE_SOURCE_UNREADABLE",
        format!(
            "cannot read the {store} of the profile {}: {why}",
            profile_dir.display()
        ),
    )
    .with_details(serde_json::json!({
        "profile": profile_dir.display().to_string(),
        "store": store,
    }))
}

/// Every key/value of a LevelDB directory, read from a private copy.
pub fn read_leveldb_entries(dir: &Path) -> Result<Vec<Entry>, String> {
    let copy = crate::source::PrivateDirCopy::of(dir, &["LOCK"])
        .map_err(|error| format!("cannot copy the store: {}", error.kind()))?;
    let path = copy.path().to_path_buf();
    // `rusty-leveldb` may panic on some corrupt inputs: a panic is a corrupt store.
    let read = std::panic::catch_unwind(move || -> Result<Vec<Entry>, String> {
        let options = rusty_leveldb::Options {
            create_if_missing: false,
            ..Default::default()
        };
        let mut db = rusty_leveldb::DB::open(&path, options).map_err(|error| error.to_string())?;
        let mut iter = db.new_iter().map_err(|error| error.to_string())?;
        let mut entries = Vec::new();
        while let Some((key, value)) = rusty_leveldb::LdbIterator::next(&mut iter) {
            entries.push((key, value));
        }
        drop(iter);
        let _ = db.close();
        Ok(entries)
    });
    drop(copy);
    match read {
        Ok(result) => result,
        Err(_) => Err("the database is corrupt".into()),
    }
}

/// Decode one area of a profile. A missing store is empty (`present:false`); a store
/// that cannot be copied, opened or read is `STORAGE_SOURCE_UNREADABLE`.
pub fn read_area(profile_dir: &Path, area: StorageArea) -> Result<DecodedWebStorage, CommandError> {
    let dir = store_dir(profile_dir, area);
    if !dir.exists() {
        return Ok(DecodedWebStorage::default());
    }
    if !dir.join("CURRENT").is_file() {
        return Err(unreadable(
            profile_dir,
            area,
            "the store has no CURRENT file",
        ));
    }
    let entries = read_leveldb_entries(&dir).map_err(|why| unreadable(profile_dir, area, why))?;
    Ok(match area {
        StorageArea::Local => decode_local_storage(entries),
        StorageArea::Session => decode_session_storage(entries),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }
    fn local_key(storage_key: &str, key: &[u8]) -> Vec<u8> {
        let mut out = b"_".to_vec();
        out.extend_from_slice(storage_key.as_bytes());
        out.push(0);
        out.extend_from_slice(key);
        out
    }
    fn latin1(text: &str) -> Vec<u8> {
        let mut out = vec![1u8];
        out.extend(text.chars().map(|c| c as u8));
        out
    }
    fn wide(text: &str) -> Vec<u8> {
        let mut out = vec![0u8];
        out.extend(utf16(text));
        out
    }
    fn items(decoded: &DecodedWebStorage, origin: &str) -> Vec<(String, String)> {
        decoded
            .origins
            .iter()
            .find(|o| o.origin == origin)
            .map(|o| {
                o.items
                    .iter()
                    .map(|i| (i.key.clone(), i.value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }
    fn pair(key: &str, value: &str) -> (String, String) {
        (key.into(), value.into())
    }

    #[test]
    fn s040_r07_local_storage_decodes_latin1_and_utf16_and_skips_metadata() {
        let entries = vec![
            (b"VERSION".to_vec(), b"1".to_vec()),
            (b"META:http://localhost:4200".to_vec(), vec![8, 1, 16, 4]),
            (b"METAACCESS:http://localhost:4200".to_vec(), vec![8, 1]),
            (
                local_key("http://localhost:4200", &latin1("token")),
                latin1("abc"),
            ),
            (
                local_key("http://localhost:4200", &latin1("latin")),
                latin1("café"),
            ),
            (
                local_key("http://localhost:4200", &wide("clé")),
                wide("ñandú ☃"),
            ),
            (
                local_key("http://localhost:3000", &latin1("a")),
                latin1("1"),
            ),
            (
                local_key("https://app.example.com", &latin1("b")),
                wide("😀"),
            ),
        ];
        let decoded = decode_local_storage(entries);
        assert!(decoded.present);
        assert!(decoded.skipped.is_empty(), "{:?}", decoded.skipped);
        let names: Vec<&str> = decoded.origins.iter().map(|o| o.origin.as_str()).collect();
        assert_eq!(
            names,
            [
                "http://localhost:3000",
                "http://localhost:4200",
                "https://app.example.com"
            ]
        );
        assert_eq!(
            items(&decoded, "http://localhost:4200"),
            vec![
                pair("clé", "ñandú ☃"),
                pair("latin", "café"),
                pair("token", "abc")
            ]
        );
        assert_eq!(
            items(&decoded, "https://app.example.com"),
            vec![pair("b", "😀")]
        );
    }

    #[test]
    fn s040_r07_local_storage_skips_partitioned_unsupported_and_invalid() {
        let entries = vec![
            // Third-party (partitioned) and nonce keys use `^` fields.
            (
                local_key("https://embed.test/^0https://top.test", &latin1("k")),
                latin1("v"),
            ),
            (
                local_key("https://embed.test/^112345^267890", &latin1("k")),
                latin1("v"),
            ),
            (
                local_key("chrome-extension://abcdef", &latin1("k")),
                latin1("v"),
            ),
            // Trailing slash is not the localStorage form.
            (
                local_key("http://localhost:4200/", &latin1("k")),
                latin1("v"),
            ),
            // Unknown format byte, odd UTF-16 payload, missing separator.
            (local_key("http://ok.test", &[7, b'k']), latin1("v")),
            (local_key("http://ok.test", &latin1("k")), vec![0, 0x41]),
            (b"_http://ok.test".to_vec(), latin1("v")),
            (local_key("http://ok.test", &latin1("good")), latin1("v")),
        ];
        let decoded = decode_local_storage(entries);
        assert_eq!(decoded.skipped.get(SKIP_PARTITIONED), Some(&2));
        assert_eq!(decoded.skipped.get(SKIP_UNSUPPORTED_ORIGIN), Some(&1));
        assert_eq!(decoded.skipped.get(SKIP_INVALID), Some(&4));
        assert_eq!(items(&decoded, "http://ok.test"), vec![pair("good", "v")]);
        assert_eq!(decoded.origins.len(), 1);
    }

    const NS1: &str = "1a20830c_ee6d_47a7_832d_76d935415702";
    const NS2: &str = "f4fb4a78_627d_4dc3_9a92_16e9da158884";

    fn namespace(id: &str, storage_key: &str, map: i64) -> (Vec<u8>, Vec<u8>) {
        (
            format!("namespace-{id}-{storage_key}").into_bytes(),
            map.to_string().into_bytes(),
        )
    }
    fn map_entry(map: i64, key: &str, value: &str) -> (Vec<u8>, Vec<u8>) {
        (format!("map-{map}-{key}").into_bytes(), utf16(value))
    }

    #[test]
    fn s040_r08_session_storage_unites_namespaces_and_skips_conflicts() {
        let entries = vec![
            (b"next-map-id".to_vec(), b"3".to_vec()),
            (b"version".to_vec(), b"1".to_vec()),
            map_entry(0, "shared", "x"),
            map_entry(0, "tab", "one"),
            map_entry(0, "only0", "ñandú ☃"),
            map_entry(1, "shared", "x"),
            map_entry(1, "tab", "two"),
            map_entry(1, "only1", "b"),
            map_entry(2, "k", "v"),
            namespace(NS1, "http://localhost:4200/", 0),
            namespace(NS2, "http://localhost:4200/", 1),
            namespace(NS2, "http://localhost:3000/", 2),
        ];
        let decoded = decode_session_storage(entries);
        assert_eq!(
            items(&decoded, "http://localhost:4200"),
            vec![
                pair("only0", "ñandú ☃"),
                pair("only1", "b"),
                pair("shared", "x")
            ]
        );
        assert_eq!(
            items(&decoded, "http://localhost:3000"),
            vec![pair("k", "v")]
        );
        assert_eq!(decoded.skipped.get(SKIP_CONFLICTING), Some(&1));
    }

    #[test]
    fn s040_r08_session_storage_shared_maps_skip_partitioned_and_invalid() {
        let entries = vec![
            map_entry(5, "a", "1"),
            map_entry(6, "p1", "1"),
            map_entry(6, "p2", "2"),
            (b"map-5-odd".to_vec(), vec![0x41]),
            // Two tabs sharing one map (a cloned namespace) never conflict.
            namespace(NS1, "https://app.example.com/", 5),
            namespace(NS2, "https://app.example.com/", 5),
            namespace(NS1, "https://embed.test/^0https://top.test", 6),
            // localStorage form (no trailing slash) is not a sessionStorage key.
            namespace(NS2, "https://bad.test", 5),
            (b"namespace-short".to_vec(), b"1".to_vec()),
            (
                format!("namespace-{NS1}-https://x.test/").into_bytes(),
                b"nan".to_vec(),
            ),
        ];
        let decoded = decode_session_storage(entries);
        assert_eq!(
            items(&decoded, "https://app.example.com"),
            vec![pair("a", "1")]
        );
        assert_eq!(decoded.skipped.get(SKIP_PARTITIONED), Some(&2));
        // 2 bad namespace entries + the odd value (once per origin) + bad.test's map (2).
        assert_eq!(decoded.skipped.get(SKIP_INVALID), Some(&5));
        assert!(!decoded.skipped.contains_key(SKIP_CONFLICTING));
        assert_eq!(decoded.origins.len(), 1);
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/web-storage")
            .join(name)
    }

    /// The fixture is a real Chromium profile (see `scripts/make-webstorage-fixture.py`).
    #[test]
    fn s040_r07_reads_a_real_chromium_local_storage() {
        let decoded = read_area(&fixture("Default"), StorageArea::Local).unwrap();
        assert_eq!(
            items(&decoded, "http://localhost:47801"),
            vec![
                pair("authToken", "nz-fixture-token-47801"),
                pair("latin", "café"),
                pair("prefs", "ñandú ☃"),
            ]
        );
        assert_eq!(
            items(&decoded, "http://localhost:47802"),
            vec![pair("authToken", "nz-fixture-token-47802")]
        );
        assert!(decoded.skipped.is_empty(), "{:?}", decoded.skipped);
    }

    #[test]
    fn s040_r08_reads_a_real_chromium_session_storage() {
        let decoded = read_area(&fixture("Default"), StorageArea::Session).unwrap();
        assert_eq!(
            items(&decoded, "http://localhost:47801"),
            vec![
                pair("shared", "x"),
                pair("tabToken", "nz-fixture-session-47801")
            ]
        );
        // Two tabs of 47802 disagree on `tab`.
        assert_eq!(
            items(&decoded, "http://localhost:47802"),
            vec![pair("shared", "y")]
        );
        assert_eq!(decoded.skipped.get(SKIP_CONFLICTING), Some(&1));
    }

    #[test]
    fn s040_r09_missing_store_is_empty_and_profile_is_untouched() {
        let tmp = crate::source::testutil::TempDir::new("ws-missing");
        let decoded = read_area(tmp.path(), StorageArea::Local).unwrap();
        assert!(!decoded.present);
        assert!(decoded.origins.is_empty());
        // Reading the fixture leaves its files byte-identical (the copy is private).
        let dir = store_dir(&fixture("Default"), StorageArea::Local);
        let before = snapshot(&dir);
        read_area(&fixture("Default"), StorageArea::Local).unwrap();
        assert_eq!(before, snapshot(&dir));
    }

    fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read(entry.path()).unwrap(),
                )
            })
            .collect();
        files.sort();
        files
    }

    /// A store whose entries live in snappy-compressed `.ldb` tables (a long-running
    /// browser compacts its log into tables), not only in the `.log`.
    #[test]
    fn s040_r07_reads_compacted_snappy_tables() {
        let tmp = crate::source::testutil::TempDir::new("ws-tables");
        let profile = tmp.path().join("Default");
        let dir = store_dir(&profile, StorageArea::Local);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let options = rusty_leveldb::Options {
                compressor: 1, // snappy, as Chromium writes tables
                ..Default::default()
            };
            let mut db = rusty_leveldb::DB::open(&dir, options).unwrap();
            db.put(b"VERSION", b"1").unwrap();
            for i in 0..200 {
                db.put(
                    &local_key("http://localhost:4200", &latin1(&format!("k{i:03}"))),
                    &wide(&"ñ".repeat(100)),
                )
                .unwrap();
            }
            db.flush().unwrap();
            db.compact_range(b"\x00", b"\xff").unwrap();
            db.close().unwrap();
        }
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .any(|entry| entry.file_name().to_string_lossy().ends_with(".ldb")),
            "the store has tables"
        );
        let decoded = read_area(&profile, StorageArea::Local).unwrap();
        assert_eq!(decoded.origins.len(), 1);
        assert_eq!(decoded.origins[0].items.len(), 200);
        assert_eq!(decoded.origins[0].items[7].value, "ñ".repeat(100));
    }

    #[test]
    fn s040_r09_corrupt_store_is_unreadable_with_the_profile_path() {
        let tmp = crate::source::testutil::TempDir::new("ws-corrupt");
        let profile = tmp.path().join("Default");
        let dir = store_dir(&profile, StorageArea::Local);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("CURRENT"), b"MANIFEST-000009\n").unwrap();
        std::fs::write(
            dir.join("MANIFEST-000009"),
            b"garbage that is not a manifest",
        )
        .unwrap();
        let error = read_area(&profile, StorageArea::Local).unwrap_err();
        assert_eq!(error.code, "STORAGE_SOURCE_UNREADABLE");
        assert!(error.message.contains(&profile.display().to_string()));
        let no_current = tmp.path().join("P2");
        std::fs::create_dir_all(store_dir(&no_current, StorageArea::Session)).unwrap();
        assert_eq!(
            read_area(&no_current, StorageArea::Session)
                .unwrap_err()
                .code,
            "STORAGE_SOURCE_UNREADABLE"
        );
    }
}
