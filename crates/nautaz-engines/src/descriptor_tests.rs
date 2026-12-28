use super::*;
use nautaz_update::keys::generate;
use serde_json::json;

pub(crate) fn sample() -> Value {
    let sha = "ab".repeat(32);
    json!({
        "schema": SCHEMA,
        "engine": "chromium",
        "version": "154.0.34+g14c5a08+chromium-154.0.8037.98",
        "nautazVersion": "0.10.0",
        "buildId": "154.0.34-nautaz0.10.0-0123456789ab",
        "platform": "linux-x86_64",
        "contractVersion": 1,
        "modes": ["headless", "desktop"],
        "entrypoint": "bin/nautaz",
        "libraryDir": "lib",
        "components": [
            {
                "role": "runtime",
                "contentSha256": "",
                "archive": {"file": "r.tar.gz", "size": 20, "sha256": sha},
                "files": [
                    {"path": "lib/libcef.so", "size": 7, "sha256": sha},
                    {"path": "share/CREDITS.html", "size": 3, "sha256": sha},
                ],
                "licenses": ["share/CREDITS.html"],
            },
            {
                "role": "adapter",
                "contentSha256": "",
                "archive": {"file": "a.tar.gz", "size": 10, "sha256": sha},
                "files": [
                    {"path": "bin/nautaz", "size": 4, "sha256": sha, "executable": true},
                    {"path": "share/LICENSE", "size": 2, "sha256": sha},
                ],
                "licenses": ["share/LICENSE"],
            },
        ],
        "provenance": {"commit": "abc"},
    })
    .identified()
}

/// Test descriptors are edited after being written: this puts the matching identity back.
trait Identified {
    fn identified(self) -> Self;
}

impl Identified for Value {
    fn identified(mut self) -> Self {
        for part in self["components"].as_array_mut().into_iter().flatten() {
            if let Ok(files) = serde_json::from_value::<Vec<FileEntry>>(part["files"].clone()) {
                part["contentSha256"] = json!(content_sha256(&files));
            }
        }
        self
    }
}

fn code(value: &Value) -> &'static str {
    Descriptor::parse(value.to_string().as_bytes())
        .map(|_| "ok")
        .unwrap_or_else(|error| error.code)
}

fn with(pointer: &str, value: Value) -> Value {
    let mut changed = sample();
    *changed.pointer_mut(pointer).unwrap() = value;
    if pointer.contains("/files") {
        changed = changed.identified();
    }
    changed
}

#[test]
fn e05_a_valid_descriptor_is_read_and_unknown_fields_are_tolerated() {
    let mut value = sample();
    value["laterField"] = json!({"x": 1});
    let descriptor = Descriptor::parse(value.to_string().as_bytes()).unwrap();
    assert_eq!(descriptor.engine_name(), Some(EngineName::Chromium));
    assert_eq!(descriptor.expanded_bytes(), 16);
    assert_eq!(descriptor.component(Role::Runtime).expanded_bytes(), 10);
    assert_eq!(descriptor.modes, Mode::ALL);
    let files = &descriptor.component(Role::Adapter).files;
    assert!(files[0].executable && !files[1].executable);
}

#[test]
fn e08_a_component_is_identified_by_its_files_and_not_by_its_archive() {
    let read = |value: Value| Descriptor::parse(value.to_string().as_bytes()).unwrap();
    let id = |value: Value| read(value).component(Role::Runtime).id();
    let original = id(sample());
    assert!(original.starts_with("runtime-") && original.len() == "runtime-".len() + 32);
    for (pointer, value) in [
        ("/nautazVersion", json!("0.11.0")),
        ("/components/0/archive/sha256", json!("cd".repeat(32))),
        ("/components/1/files/0/size", json!(5)),
    ] {
        assert_eq!(id(with(pointer, value)), original, "{pointer}");
    }
    let mut reordered = sample();
    reordered["components"][0]["files"]
        .as_array_mut()
        .unwrap()
        .reverse();
    assert_eq!(id(reordered), original);
    for (pointer, value) in [
        ("/components/0/files/0/sha256", json!("cd".repeat(32))),
        ("/components/0/files/0/size", json!(8)),
        ("/components/0/files/1/path", json!("share/OTHER")),
    ] {
        let mut changed = with(pointer, value);
        changed["components"][0]["licenses"] =
            json!([changed["components"][0]["files"][1]["path"]]);
        assert_ne!(id(changed), original, "{pointer}");
    }
    let mut executable = sample();
    executable["components"][0]["files"][0]["executable"] = json!(true);
    assert_ne!(id(executable.identified()), original);
    // The declared identity is checked, not believed.
    let lie = with("/components/0/contentSha256", json!("ab".repeat(32)));
    assert_eq!(code(&lie), "ENGINE_PACKAGE_INVALID");
}

#[test]
fn e08_an_engine_is_exactly_one_runtime_and_one_adapter() {
    let parts = sample()["components"].as_array().unwrap().clone();
    let (runtime, adapter) = (&parts[0], &parts[1]);
    for components in [
        json!([]),
        json!([runtime]),
        json!([adapter]),
        json!([runtime, runtime]),
        json!([runtime, adapter, adapter]),
    ] {
        let value = with("/components", components);
        assert_eq!(code(&value), "ENGINE_PACKAGE_INVALID");
    }
    assert_eq!(code(&with("/components", json!([adapter, runtime]))), "ok");
}

#[test]
fn m09_paths_that_could_leave_the_folder_are_refused() {
    for path in [
        "/etc/passwd",
        "../x",
        "lib/../../x",
        "lib/./x",
        "./x",
        "",
        "lib//x",
        "lib/",
        "lib\\..\\x",
        "lib/\u{0}x",
        "lib/\nx",
    ] {
        let value = with("/components/0/files/1/path", json!(path));
        assert_eq!(code(&value), "ENGINE_PACKAGE_INVALID", "{path:?}");
    }
    // The same path twice, and a file used as a folder.
    assert_eq!(
        code(&with("/components/0/files/1/path", json!("lib/libcef.so"))),
        "ENGINE_PACKAGE_INVALID"
    );
    assert_eq!(
        code(&with("/components/0/files/1/path", json!("lib"))),
        "ENGINE_PACKAGE_INVALID"
    );
}

#[test]
fn m09_size_and_count_limits() {
    let too_big = with("/components/0/files/1/size", json!(MAX_EXPANDED_BYTES));
    assert_eq!(code(&too_big), "ENGINE_PACKAGE_INVALID");
    // The sum must not wrap around.
    let wrap = with("/components/0/files/1/size", json!(u64::MAX));
    assert_eq!(code(&wrap), "ENGINE_PACKAGE_INVALID");
    assert_eq!(
        code(&with(
            "/components/0/archive/size",
            json!(MAX_ARCHIVE_BYTES + 1)
        )),
        "ENGINE_PACKAGE_INVALID"
    );
    let files: Vec<Value> = (0..=MAX_FILES)
        .map(|n| json!({"path": format!("f{n}"), "size": 0, "sha256": "ab".repeat(32)}))
        .collect();
    assert_eq!(
        code(&with("/components/0/files", json!(files))),
        "ENGINE_PACKAGE_INVALID"
    );
}

#[test]
fn m08_malformed_fields_are_refused_with_their_own_code() {
    for (pointer, value, expected) in [
        (
            "/schema",
            json!("nautaz.engine/v2"),
            "ENGINE_PACKAGE_INVALID",
        ),
        ("/engine", json!("gecko"), "ENGINE_UNKNOWN"),
        ("/buildId", json!("../x"), "ENGINE_PACKAGE_INVALID"),
        ("/buildId", json!(".hidden"), "ENGINE_PACKAGE_INVALID"),
        ("/buildId", json!("a/b"), "ENGINE_PACKAGE_INVALID"),
        ("/buildId", json!(""), "ENGINE_PACKAGE_INVALID"),
        ("/platform", json!("linux/x86"), "ENGINE_PACKAGE_INVALID"),
        ("/modes", json!([]), "ENGINE_PACKAGE_INVALID"),
        ("/version", json!(""), "ENGINE_PACKAGE_INVALID"),
        (
            "/components/0/archive/sha256",
            json!("AB"),
            "ENGINE_PACKAGE_INVALID",
        ),
        (
            "/components/0/files/0/sha256",
            json!("zz"),
            "ENGINE_PACKAGE_INVALID",
        ),
        ("/components/1/files", json!([]), "ENGINE_PACKAGE_INVALID"),
        // The entrypoint and the licences must be files of the package.
        ("/entrypoint", json!("bin/other"), "ENGINE_PACKAGE_INVALID"),
        (
            "/entrypoint",
            json!("share/LICENSE"),
            "ENGINE_PACKAGE_INVALID",
        ),
        ("/libraryDir", json!("bin"), "ENGINE_PACKAGE_INVALID"),
        ("/libraryDir", json!("../lib"), "ENGINE_PACKAGE_INVALID"),
        (
            "/components/0/licenses",
            json!([]),
            "ENGINE_PACKAGE_INVALID",
        ),
        (
            "/components/0/licenses",
            json!(["LICENSE"]),
            "ENGINE_PACKAGE_INVALID",
        ),
        // The archive is looked for next to the descriptor, nowhere else.
        (
            "/components/0/archive/file",
            json!("../r.tar.gz"),
            "ENGINE_PACKAGE_INVALID",
        ),
        (
            "/components/0/archive/file",
            json!("/tmp/r.tar.gz"),
            "ENGINE_PACKAGE_INVALID",
        ),
    ] {
        assert_eq!(
            code(&with(pointer, value.clone())),
            expected,
            "{pointer} {value}"
        );
    }
}

#[test]
fn m08_only_a_trusted_signature_opens_a_descriptor() {
    let key = generate().unwrap();
    let other = generate().unwrap();
    let payload = sample().to_string().into_bytes();
    let signed = serde_json::to_vec(&sign(&payload, &key).unwrap()).unwrap();
    let trusted = [other.verifying_key(), key.verifying_key()];
    let verified = verify(&signed, &trusted).unwrap();
    assert_eq!(verified.payload, payload);
    assert_eq!(verified.descriptor.engine, "chromium");
    assert_eq!(
        verified.key_id,
        nautaz_update::keys::key_id(&key.verifying_key())
    );

    let code = |bytes: &[u8], keys: &[VerifyingKey]| verify(bytes, keys).unwrap_err().code;
    assert_eq!(
        code(&signed, &[other.verifying_key()]),
        "ENGINE_SIGNATURE_INVALID"
    );
    assert_eq!(code(&signed, &[]), "ENGINE_SIGNATURE_INVALID");
    // An unsigned descriptor is not an envelope.
    assert_eq!(code(&payload, &trusted), "ENGINE_SIGNATURE_INVALID");
    // One byte of the payload changed.
    let mut envelope: Value = serde_json::from_slice(&signed).unwrap();
    let mut text = envelope["payload"].as_str().unwrap().to_string();
    let last = if text.starts_with('A') { "B" } else { "A" };
    text.replace_range(0..1, last);
    envelope["payload"] = json!(text);
    assert_eq!(
        code(envelope.to_string().as_bytes(), &trusted),
        "ENGINE_SIGNATURE_INVALID"
    );
}

#[test]
fn m08_a_nautaz_update_signature_is_not_an_engine_signature() {
    use nautaz_update::envelope;
    let key = generate().unwrap();
    let payload = sample().to_string().into_bytes();
    // Same key and bytes, signed for the other purpose and relabelled.
    let mut signed = envelope::sign("nautaz.update.signed/v1", &payload, &key);
    signed.schema = ENVELOPE_SCHEMA.into();
    let bytes = serde_json::to_vec(&signed).unwrap();
    assert_eq!(
        verify(&bytes, &[key.verifying_key()]).unwrap_err().code,
        "ENGINE_SIGNATURE_INVALID"
    );
}

#[test]
fn m08_an_invalid_descriptor_is_never_signed() {
    let key = generate().unwrap();
    let bad = with("/components/0/files/1/path", json!("../x")).to_string();
    assert_eq!(
        sign(bad.as_bytes(), &key).unwrap_err().code,
        "ENGINE_PACKAGE_INVALID"
    );
}

#[test]
fn m16_only_chromium_enters_the_process_of_nautaz() {
    let parse = |engine: &str, execution: Option<&str>, modes: Value| {
        let mut changed = sample();
        changed["engine"] = engine.into();
        changed["modes"] = modes;
        if let Some(execution) = execution {
            changed["execution"] = execution.into();
        }
        code(&changed)
    };
    let headless = || json!(["headless"]);
    assert_eq!(parse("firefox", Some("executor"), headless()), "ok");
    for (engine, execution, modes) in [
        ("firefox", None, headless()),
        ("firefox", Some("embedded"), headless()),
        ("chromium", Some("executor"), headless()),
        ("firefox", Some("executor"), json!(["headless", "desktop"])),
        ("firefox", Some("plugin"), headless()),
    ] {
        assert_eq!(
            parse(engine, execution, modes),
            "ENGINE_PACKAGE_INVALID",
            "{engine} {execution:?}"
        );
    }
}

/// Firefox as Mozilla publishes it, with our executor (spec 047).
pub(crate) fn firefox() -> Value {
    let mut value = sample();
    value["engine"] = "firefox".into();
    value["version"] = "162.0.2".into();
    value["buildId"] = "162.0.2-nautaz0.10.0-0123456789ab".into();
    value["engineBuild"] = "20261218144139".into();
    value["execution"] = "executor".into();
    value["modes"] = json!(["headless"]);
    value["contractVersion"] = nautaz_protocol::EXECUTOR_CONTRACT.into();
    value["libraryDir"] = ".".into();
    let runtime = &mut value["components"][0];
    runtime["archive"]["file"] = "firefox-162.0.2.tar.xz".into();
    runtime["archive"]["format"] = "tar.xz".into();
    runtime["files"][0]["path"] = "firefox/firefox".into();
    runtime["files"][1]["path"] = "firefox/omni.ja".into();
    runtime["licenses"] = json!([]);
    runtime["licenseUrl"] = "https://www.mozilla.org/MPL/2.0/".into();
    value.identified()
}

#[test]
fn m16_an_unmodified_runtime_says_where_its_licence_is() {
    assert_eq!(code(&firefox()), "ok");
    let with = |pointer: &str, value: Value| {
        let mut changed = firefox();
        *changed.pointer_mut(pointer).unwrap() = value;
        code(&changed)
    };
    for bad in [
        json!(null),
        json!(""),
        json!("http://www.mozilla.org/MPL/2.0/"),
        json!("https://"),
        json!("https://example.com/a b"),
        json!("https://example.com/\n"),
        json!("LICENSE"),
    ] {
        let found = with("/components/0/licenseUrl", bad.clone());
        assert_eq!(found, "ENGINE_PACKAGE_INVALID", "{bad}");
    }
    // Our own component always carries its licences, and so does everything Nautaz builds.
    for engine in [firefox(), sample()] {
        for part in [0, 1] {
            let mut changed = engine.clone();
            changed["components"][part]["licenses"] = json!([]);
            changed["components"][part]["licenseUrl"] = "https://example.com/".into();
            let foreign = engine["engine"] == "firefox" && part == 0;
            let expected = if foreign {
                "ok"
            } else {
                "ENGINE_PACKAGE_INVALID"
            };
            assert_eq!(code(&changed), expected, "{} {part}", engine["engine"]);
        }
    }
    // A licence that is named still has to be there.
    let named = with("/components/0/licenses", json!(["firefox/LICENSE"]));
    assert_eq!(named, "ENGINE_PACKAGE_INVALID");
}

#[test]
fn m09_the_archive_format_is_declared_and_old_descriptors_stay_the_same() {
    let read = |value: &Value| Descriptor::parse(value.to_string().as_bytes()).unwrap();
    let old = read(&sample());
    let new = read(&firefox());
    let format = |descriptor: &Descriptor, role| descriptor.component(role).archive.format;
    assert_eq!(format(&old, Role::Runtime), ArchiveFormat::TarGz);
    assert_eq!(format(&new, Role::Runtime), ArchiveFormat::TarXz);
    assert_eq!(format(&new, Role::Adapter), ArchiveFormat::TarGz);
    let written = serde_json::to_value(&old).unwrap();
    assert!(written.get("engineBuild").is_none());
    assert!(written["components"][0].get("licenseUrl").is_none());
    assert!(written["components"][0]["archive"].get("format").is_none());
    assert_eq!(
        code(&with("/components/0/archive", {
            let mut archive = sample()["components"][0]["archive"].clone();
            archive["format"] = "zip".into();
            archive
        })),
        "ENGINE_PACKAGE_INVALID"
    );
}

#[test]
fn m16_the_engine_says_its_own_build_and_the_store_another() {
    let read = |value: &Value| Descriptor::parse(value.to_string().as_bytes()).unwrap();
    let firefox_ = read(&firefox());
    assert_eq!(firefox_.build_id, "162.0.2-nautaz0.10.0-0123456789ab");
    let identity = firefox_.identity();
    assert_eq!(identity.name, EngineName::Firefox);
    assert_eq!(
        (&*identity.version, &*identity.build),
        ("162.0.2", "20261218144139")
    );
    // Without it, the build id is what the engine says, as before.
    let old = read(&sample());
    assert_eq!(old.identity().build, old.build_id);
    let mut bad = firefox();
    bad["engineBuild"] = "../x".into();
    assert_eq!(code(&bad), "ENGINE_PACKAGE_INVALID");
}

#[test]
fn m16_only_an_executor_gets_its_runtime_folder_whole() {
    assert_eq!(code(&firefox()), "ok");
    assert_eq!(
        code(&with("/libraryDir", json!("."))),
        "ENGINE_PACKAGE_INVALID"
    );
}
