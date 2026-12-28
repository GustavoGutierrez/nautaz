//! Spec 059 with a network of its own: signed releases, small shell scripts as packages.

use super::files::{Downloads, room, writable};
use super::*;
use nautaz_update::artifact::sha256_file;
use nautaz_update::keys::generate;
use nautaz_update::release::{
    EngineComponent, Notes, RELEASE_SCHEMA, ReleaseEngine, ReleaseFile, sign,
};
use std::fs;
use std::io::BufReader;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "nautaz-updates-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(fs::canonicalize(dir).unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Serves the files of a folder, and remembers which ones were asked for.
struct Shelf {
    dir: PathBuf,
    release: Mutex<Vec<u8>>,
    asked: Mutex<Vec<String>>,
    /// Stops half way through this file.
    cut: Mutex<Option<String>>,
}

impl Fetch for Shelf {
    fn release(&self) -> Result<Vec<u8>> {
        Ok(self.release.lock().unwrap().clone())
    }

    fn file(
        &self,
        file: &RemoteFile,
        to: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &AtomicBool,
    ) -> Result<()> {
        assert!(!to.exists(), "a clean start");
        self.asked.lock().unwrap().push(file.name.clone());
        let bytes = fs::read(self.dir.join(&file.name)).unwrap();
        if self.cut.lock().unwrap().as_ref() == Some(&file.name) {
            fs::write(to, &bytes[..bytes.len() / 2]).unwrap();
            return Err(UpdateError::new("UPDATE_OFFLINE", "cut"));
        }
        progress(file.size / 2);
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdateError::new("CANCELLED", "cancelled"));
        }
        fs::write(to, bytes).unwrap();
        progress(file.size);
        Ok(())
    }
}

struct World {
    temp: Temp,
    shelf: Shelf,
    key: nautaz_update::trusted::SigningKey,
    release: Release,
}

impl World {
    fn new(version: &str) -> Self {
        let temp = Temp::new();
        let dir = temp.0.join("shelf");
        fs::create_dir(&dir).unwrap();
        Self {
            shelf: Shelf {
                dir,
                release: Mutex::default(),
                asked: Mutex::default(),
                cut: Mutex::default(),
            },
            key: generate().unwrap(),
            release: Release {
                schema: RELEASE_SCHEMA.into(),
                product: "nautaz".into(),
                version: version.into(),
                published_at: None,
                notes: Notes::default(),
                min_compatible_version: "0.11.0".into(),
                files: Vec::new(),
                engines: Vec::new(),
            },
            temp,
        }
    }

    fn put(&self, name: &str, bytes: &[u8]) -> RemoteFile {
        let path = self.shelf.dir.join(name);
        fs::write(&path, bytes).unwrap();
        let (sha256, size) = sha256_file(&path).unwrap();
        RemoteFile {
            name: name.into(),
            url: format!("https://github.com/GustavoGutierrez/nautaz/releases/download/v/{name}"),
            size,
            sha256,
            installed_size: None,
        }
    }

    fn file(&mut self, id: &str, file: RemoteFile) {
        self.release.files.push(ReleaseFile {
            id: id.into(),
            file,
        });
    }

    /// A package whose programs write what they are asked to `log`.
    fn package(&self, version: &str, health: &str) -> RemoteFile {
        let top = format!("nautaz-base-{version}-linux-x86_64");
        let stage = self.temp.0.join(format!("stage-{version}"));
        let bin = stage.join(&top).join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(stage.join(&top).join("VERSION"), format!("{version}\n")).unwrap();
        let log = self.temp.0.join("log");
        let current = self.temp.0.join("app/current");
        script(
            &bin.join("nautaz-healthcheck"),
            &format!("echo health {version} >>{}\n{health}", log.display()),
        );
        script(
            &bin.join("nautaz"),
            &format!(
                "echo {version} $1 $2 while $(basename $(readlink {})) >>{}\ntest ! -e {}/refuse",
                current.display(),
                log.display(),
                self.temp.0.display()
            ),
        );
        let archive = stage.join("package.tar.gz");
        let done = Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&stage)
            .arg(&top)
            .status()
            .unwrap();
        assert!(done.success());
        self.put(&format!("{top}.tar.gz"), &fs::read(archive).unwrap())
    }

    fn engine(&mut self) {
        self.published_engine("chromium", "154", "");
    }

    fn firefox(&mut self) {
        self.published_engine("firefox", "162", "firefox-");
        let runtime = &mut self.release.engines.last_mut().unwrap().components[0];
        runtime.file.url = format!(
            "https://archive.mozilla.org/pub/firefox/releases/162/{}",
            runtime.file.name
        );
    }

    fn published_engine(&mut self, engine: &str, version: &str, prefix: &str) {
        let part = |world: &Self, role: &str| EngineComponent {
            role: role.into(),
            id: component(engine, role),
            file: world.put(&format!("{prefix}{role}.tar.gz"), role.as_bytes()),
        };
        self.release.engines.push(ReleaseEngine {
            engine: engine.into(),
            platform: current_platform(),
            version: version.into(),
            descriptor: self.put(&format!("{prefix}engine.signed.json"), b"{}"),
            components: vec![part(self, "runtime"), part(self, "adapter")],
        });
    }

    fn installed_engine(&self, reused: bool) {
        self.installed_engines(&["chromium"], reused);
    }

    /// The registry of a store with those engines, and the runtimes of the release if `reused`.
    fn installed_engines(&self, engines: &[&str], reused: bool) {
        let store = self.temp.0.join("engines");
        fs::create_dir_all(&store).unwrap();
        fs::set_permissions(&store, fs::Permissions::from_mode(0o755)).unwrap();
        let build = json!({
            "platform": current_platform(), "version": "153", "nautazVersion": "0.11.0",
            "descriptorSha256": "0", "keyId": "k", "components": [], "sizeBytes": 1,
            "installedAt": 1,
        });
        let entry = json!({"active": "old", "previous": null, "builds": {"old": build}});
        let entries: serde_json::Map<String, Value> = engines
            .iter()
            .map(|engine| (engine.to_string(), entry.clone()))
            .collect();
        let registry = json!({"schemaVersion": 1, "engines": entries});
        fs::write(store.join("registry.json"), registry.to_string()).unwrap();
        for engine in engines.iter().filter(|_| reused) {
            let id = component(engine, "runtime");
            fs::create_dir_all(store.join("components").join(id)).unwrap();
        }
    }

    fn publish(&self) {
        let bytes = serde_json::to_vec(&self.release).unwrap();
        let signed = sign(&bytes, &self.key).unwrap();
        *self.shelf.release.lock().unwrap() = serde_json::to_vec(&signed).unwrap();
    }

    fn this(&self, copy: Copy) -> Installation {
        Installation {
            version: Version::parse("0.11.0").unwrap(),
            copy,
            keys: vec![self.key.verifying_key()],
            settings: Some(self.temp.0.join("config/updates.json")),
            cache: Some(self.temp.0.join("cache")),
            engines: Some(self.temp.0.join("engines")),
        }
    }

    /// A light copy of 0.11.0 set up by the person.
    fn light(&self) -> Installation {
        let old = self.package("0.11.0", "true");
        let unpacked = self
            .temp
            .0
            .join("stage-0.11.0")
            .join(old.name.trim_end_matches(".tar.gz"));
        let root = self.temp.0.join("app");
        nautaz_update::install::setup(&root, &unpacked).unwrap();
        self.this(Copy::Managed {
            root,
            variant: Variant::Light,
        })
    }

    fn update(&self, this: &Installation) -> Result<Value> {
        self.publish();
        let found = this.look(&self.shelf)?;
        this.install(
            &self.shelf,
            &found,
            &AtomicBool::new(false),
            &mut |_, _, _| {},
            false,
        )
    }

    /// A Debian package with the programs of [`Self::package`].
    #[cfg(target_os = "linux")]
    fn deb(&self, version: &str, health: &str) -> RemoteFile {
        self.package(version, health);
        let stage = self.temp.0.join(format!("stage-{version}"));
        let root = stage.join("deb");
        fs::create_dir_all(root.join("opt")).unwrap();
        fs::create_dir(root.join("DEBIAN")).unwrap();
        let top = format!("nautaz-base-{version}-linux-x86_64");
        fs::rename(stage.join(top), root.join("opt/nautaz")).unwrap();
        fs::write(
            root.join("DEBIAN/control"),
            format!("Package: nautaz\nVersion: {version}\nArchitecture: amd64\nMaintainer: t <t@t>\nDescription: t\n"),
        )
        .unwrap();
        let name = format!("nautaz_{version}_amd64.deb");
        let done = Command::new("dpkg-deb")
            .args(["--root-owner-group", "--build"])
            .args([&root, &stage.join(&name)])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(done.success());
        self.put(&name, &fs::read(stage.join(&name)).unwrap())
    }

    /// The update of a Debian package as the user; `privileged` stands for root.
    #[cfg(target_os = "linux")]
    fn update_deb(&self, privileged: &dyn Fn(&[u8], &Path) -> Result<()>) -> Result<()> {
        self.publish();
        let this = self.this(Copy::Deb {
            variant: Variant::Light,
        });
        let found = this.look(&self.shelf)?;
        let plan = this.plan(&found.release.release)?;
        let downloads = Downloads::open(this.cache.as_deref(), &found.release.release.version)?;
        let cancel = AtomicBool::new(false);
        let mut quiet = |_: Step, _: u64, _: u64| {};
        let files: Vec<&RemoteFile> = std::iter::once(&plan.file)
            .chain(plan.engines.iter().flat_map(EnginePlan::files))
            .collect();
        downloads.get(&self.shelf, &files, &[], &cancel, &mut quiet)?;
        this.replace_package(&found, &plan, &downloads, &mut quiet, privileged)
    }

    fn current(&self) -> String {
        let link = fs::read_link(self.temp.0.join("app/current")).unwrap();
        link.file_name().unwrap().to_str().unwrap().into()
    }

    fn log(&self) -> String {
        fs::read_to_string(self.temp.0.join("log")).unwrap_or_default()
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.shelf.asked.lock().unwrap())
    }
}

fn component(engine: &str, role: &str) -> String {
    let content = if engine == "chromium" { "a" } else { "b" };
    format!("{role}-{}", content.repeat(64))
}

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a01_only_a_release_of_a_trusted_key_is_looked_at_and_an_older_one_is_refused() {
    let mut world = World::new("0.12.0");
    let file = world.put("base", b"x");
    world.file("linux-base-x86_64", file);
    let this = world.light();
    world.publish();
    let found = this.look(&world.shelf).unwrap();
    assert_eq!(found.offer, Offer::Available);
    assert!(world.asked().is_empty(), "nothing but the release");
    assert_eq!(
        this.load_settings().unwrap().newest_seen.as_deref(),
        Some("0.12.0")
    );
    // Somebody serves the signed release of last year again.
    world.release.version = "0.11.5".into();
    world.publish();
    let error = this.look(&world.shelf).map(drop).unwrap_err();
    assert_eq!(error.code, "RELEASE_OLDER_THAN_SEEN");
    world.release.version = "0.13.0".into();
    world.key = generate().unwrap();
    world.publish();
    let error = this.look(&world.shelf).map(drop).unwrap_err();
    assert_eq!(error.code, "UNKNOWN_KEY");
    assert_eq!(
        this.load_settings().unwrap().newest_seen.as_deref(),
        Some("0.12.0")
    );
}

#[test]
fn a08_the_light_copy_updates_with_its_engine_in_the_only_safe_order() {
    let mut world = World::new("0.12.0");
    let file = world.package("0.12.0", "true");
    world.file("linux-base-x86_64", file);
    world.engine();
    let this = world.light();
    world.installed_engine(true);
    let plan = this.plan(&world.release).unwrap().engines;
    assert_eq!((plan.len(), &*plan[0].reused), (1, &["runtime".into()][..]));
    let done = world.update(&this).unwrap();
    assert_eq!(done["outcome"], "installed");
    assert_eq!(done["engine"], "154");
    let asked = world.asked();
    assert!(asked.contains(&"adapter.tar.gz".to_string()), "{asked:?}");
    assert!(!asked.contains(&"runtime.tar.gz".to_string()), "{asked:?}");
    // The new base installs its own engine while the old one is still the current one.
    assert_eq!(
        world.log(),
        "health 0.12.0\n0.12.0 engines install while 0.11.0\n"
    );
    assert_eq!(world.current(), "0.12.0");
    assert!(!world.temp.0.join("cache/0.12.0").exists());
}

#[test]
fn a08_every_installed_engine_goes_with_the_new_version_and_no_other() {
    let mut world = World::new("0.12.0");
    let file = world.package("0.12.0", "true");
    world.file("linux-base-x86_64", file);
    world.engine();
    world.firefox();
    let this = world.light();
    let show = |world: &World| {
        world.publish();
        this.describe(&this.look(&world.shelf).unwrap())
    };
    // Only Firefox: Chromium is not added.
    world.installed_engines(&["firefox"], true);
    let shown = show(&world);
    assert_eq!(shown["engine"], Value::Null, "Chromium, as 0.11.0 wrote it");
    assert_eq!(shown["engines"][0]["name"], "firefox");
    assert_eq!(shown["engines"][0]["download"], json!(["adapter"]));
    assert_eq!(shown["engines"][0]["reused"], json!(["runtime"]));
    world.installed_engines(&["chromium", "firefox"], true);
    let shown = show(&world);
    assert_eq!(shown["engine"]["name"], "chromium");
    assert_eq!(shown["engines"].as_array().unwrap().len(), 2);
    let done = world.update(&this).unwrap();
    assert_eq!(done["engine"], "154");
    assert_eq!(
        done["engines"],
        json!({"chromium": "154", "firefox": "162"})
    );
    let mut asked = world.asked();
    asked.sort();
    assert_eq!(
        asked,
        [
            "adapter.tar.gz",
            "engine.signed.json",
            "firefox-adapter.tar.gz",
            "firefox-engine.signed.json",
            "nautaz-base-0.12.0-linux-x86_64.tar.gz",
        ]
    );
    let install = "0.12.0 engines install while 0.11.0\n";
    assert_eq!(world.log(), format!("health 0.12.0\n{install}{install}"));
    assert_eq!(world.current(), "0.12.0");
}

#[test]
fn a08_a_release_without_one_of_the_engines_leaves_them_all_as_they_are() {
    let mut world = World::new("0.12.0");
    let file = world.package("0.12.0", "true");
    world.file("linux-base-x86_64", file);
    world.engine();
    let this = world.light();
    world.installed_engines(&["chromium", "firefox"], false);
    let error = world.update(&this).unwrap_err();
    assert_eq!(error.code, "UPDATE_FILE_MISSING");
    assert!(error.message.contains("Firefox"), "{error}");
    assert!(world.asked().is_empty() && world.log().is_empty());
    assert_eq!(world.current(), "0.11.0");
}

#[test]
fn m15_an_offer_is_of_the_engine_asked_for_and_says_who_serves_it() {
    use nautaz_protocol::EngineName::{Chromium, Firefox, Webkit};
    let mut world = World::new("0.11.0");
    let file = world.package("0.11.0", "true");
    world.file("linux-base-x86_64", file);
    world.engine();
    world.firefox();
    world.publish();
    let this = world.this(Copy::Development);
    let offer = engine::offer(&this, &world.shelf, Firefox).unwrap();
    assert_eq!(offer.plan.version, "162");
    let origins: Vec<_> = offer
        .plan
        .origins()
        .into_iter()
        .map(|(host, _)| host)
        .collect();
    assert_eq!(origins, ["github.com", "archive.mozilla.org"]);
    let question = offer.question();
    for part in [
        "Firefox 162",
        "archive.mozilla.org",
        "trademark of the Mozilla Foundation",
    ] {
        assert!(question.contains(part), "{question}");
    }
    // Ubuntu 24.04 gives a test no namespaces, and there Chromium is not even offered (055, E18).
    match engine::offer(&this, &world.shelf, Chromium) {
        Ok(offer) => assert!(!offer.question().contains("Mozilla")),
        Err(error) => {
            assert_eq!(error.code, "ENGINE_SANDBOX_UNAVAILABLE");
            assert!(!nautaz_engines::sandbox::user_namespaces());
        }
    }
    let error = engine::offer(&this, &world.shelf, Webkit)
        .map(drop)
        .unwrap_err();
    assert_eq!(error.code, "UPDATE_FILE_MISSING");
    // Another version of Nautaz is published: neither engine is for this one.
    world.release.version = "0.12.0".into();
    world.publish();
    let error = engine::offer(&this, &world.shelf, Firefox)
        .map(drop)
        .unwrap_err();
    assert_eq!(error.code, "ENGINE_VERSION_MISMATCH");
    assert!(error.message.contains("Firefox is published"), "{error}");
}

#[test]
fn a08_without_an_engine_only_the_base_is_updated() {
    let mut world = World::new("0.12.0");
    let file = world.package("0.12.0", "true");
    world.file("linux-base-x86_64", file);
    world.engine();
    let this = world.light();
    world.update(&this).unwrap();
    assert_eq!(world.asked().len(), 1);
    assert_eq!(world.log(), "health 0.12.0\n");
    // With one, a release without its Chromium would leave the person without a browser.
    world.release.version = "0.13.0".into();
    world.release.engines.clear();
    world.installed_engine(false);
    assert_eq!(world.update(&this).unwrap_err().code, "UPDATE_FILE_MISSING");
    assert_eq!(world.current(), "0.12.0");
}

#[test]
fn a08_a_version_or_an_engine_that_fails_its_test_changes_nothing() {
    let mut world = World::new("0.12.0");
    let file = world.package("0.12.0", "echo no library >&2; exit 3");
    world.file("linux-base-x86_64", file);
    world.engine();
    let this = world.light();
    world.installed_engine(false);
    let error = world.update(&this).unwrap_err();
    assert_eq!(error.code, "UPDATE_TEST_FAILED");
    assert!(error.message.contains("no library"), "{error}");
    assert_eq!(world.current(), "0.11.0");
    world.release.files.clear();
    let file = world.package("0.12.0", "true");
    world.file("linux-base-x86_64", file);
    fs::write(world.temp.0.join("refuse"), "").unwrap();
    let error = world.update(&this).unwrap_err();
    assert_eq!(error.code, "UPDATE_TEST_FAILED");
    assert_eq!(world.current(), "0.11.0");
    assert!(!world.temp.0.join("app/versions/0.12.0").exists());
    // The files were fine: the next attempt does not download them again.
    world.asked();
    fs::remove_file(world.temp.0.join("refuse")).unwrap();
    world.update(&this).unwrap();
    assert!(world.asked().is_empty());
    assert_eq!(world.current(), "0.12.0");
}

#[test]
fn a10_rollback_goes_back_and_does_not_offer_the_version_left() {
    let mut world = World::new("0.12.0");
    let file = world.package("0.12.0", "true");
    world.file("linux-base-x86_64", file);
    let mut this = world.light();
    world.update(&this).unwrap();
    this.version = Version::parse("0.12.0").unwrap();
    this.rollback().unwrap();
    assert_eq!(world.current(), "0.11.0");
    this.version = Version::parse("0.11.0").unwrap();
    assert_eq!(this.look(&world.shelf).unwrap().offer, Offer::Skipped);
}

#[test]
fn a07_an_appimage_is_tested_replaced_and_can_go_back() {
    let mut world = World::new("0.12.0");
    let new = "#!/bin/sh\ntest \"$1\" = healthcheck && test -z \"$APPDIR\"\n";
    let file = world.put("n.AppImage", new.as_bytes());
    world.file("linux-appimage-x86_64", file);
    let path = world.temp.0.join("Nautaz.AppImage");
    fs::write(&path, "old").unwrap();
    let this = world.this(Copy::AppImage { path: path.clone() });
    world.update(&this).unwrap();
    assert_eq!(fs::read(&path).unwrap(), new.as_bytes());
    this.rollback().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"old");
}

#[test]
fn a09_an_altered_file_and_a_cut_download_install_nothing() {
    let mut world = World::new("0.12.0");
    let file = world.package("0.12.0", "true");
    let name = file.name.clone();
    world.file("linux-base-x86_64", file);
    let this = world.light();
    *world.shelf.cut.lock().unwrap() = Some(name.clone());
    assert_eq!(world.update(&this).unwrap_err().code, "UPDATE_OFFLINE");
    *world.shelf.cut.lock().unwrap() = None;
    let path = world.shelf.dir.join(&name);
    let good = fs::read(&path).unwrap();
    let mut bad = good.clone();
    let middle = bad.len() / 2;
    bad[middle] ^= 1;
    fs::write(&path, bad).unwrap();
    assert_eq!(
        world.update(&this).unwrap_err().code,
        "ARTIFACT_HASH_MISMATCH"
    );
    let left = fs::read_dir(world.temp.0.join("cache/0.12.0")).unwrap();
    assert_eq!(left.count(), 0, "neither the cut one nor the altered one");
    assert_eq!(world.current(), "0.11.0");
    fs::write(&path, good).unwrap();
    world.update(&this).unwrap();
}

#[test]
fn a05_a_cancelled_download_installs_nothing() {
    let mut world = World::new("0.12.0");
    let file = world.package("0.12.0", "true");
    world.file("linux-base-x86_64", file);
    let this = world.light();
    world.publish();
    let found = this.look(&world.shelf).unwrap();
    let cancel = AtomicBool::new(true);
    let error = this
        .install(&world.shelf, &found, &cancel, &mut |_, _, _| {}, false)
        .unwrap_err();
    assert_eq!(error.code, "CANCELLED");
    assert_eq!(world.current(), "0.11.0");
}

#[test]
fn a09_the_download_folder_is_private_and_of_one_update_at_a_time() {
    let temp = Temp::new();
    let cache = temp.0.join("cache");
    fs::create_dir_all(cache.join("0.1.0")).unwrap();
    let first = Downloads::open(Some(&cache), "0.12.0").unwrap();
    let mode = fs::metadata(cache.join("0.12.0")).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o700);
    assert!(!cache.join("0.1.0").exists(), "what another version left");
    let busy = Downloads::open(Some(&cache), "0.12.0").map(drop);
    assert_eq!(busy.unwrap_err().code, "UPDATE_BUSY");
    drop(first);
    // A folder somebody prepared elsewhere is not used.
    fs::remove_dir_all(cache.join("0.12.0")).unwrap();
    fs::create_dir(temp.0.join("trap")).unwrap();
    std::os::unix::fs::symlink(temp.0.join("trap"), cache.join("0.12.0")).unwrap();
    assert!(Downloads::open(Some(&cache), "0.12.0").is_err());
}

#[test]
fn a09_space_is_known_before_the_first_byte_and_shared_by_folders_of_one_disk() {
    let temp = Temp::new();
    let (a, b) = (temp.0.join("a/not/yet"), temp.0.join("b"));
    let needs = [(a.as_path(), 60), (b.as_path(), 60)];
    assert!(room(&needs, &|_| Some(120)).is_ok());
    let error = room(&needs, &|_| Some(119)).unwrap_err();
    assert_eq!(error.code, "UPDATE_DISK_FULL");
    assert!(room(&needs, &|_| None).is_ok(), "unknown");
}

#[test]
fn a07_a_copy_that_cannot_be_updated_here_says_the_exact_command() {
    let world = World::new("0.12.0");
    let obstacle = |copy| world.this(copy).obstacle();
    let deb = obstacle(Copy::Deb {
        variant: Variant::Light,
    });
    // Only where nothing can ask for permission.
    assert_eq!(deb.is_none(), deb::can_ask() || is_root());
    if let Some(deb) = deb {
        assert_eq!(deb.command.as_deref(), Some("nautaz update install"));
    }
    let unpacked = obstacle(Copy::Unpacked {
        dir: "/x/nautaz".into(),
        variant: Variant::Light,
    });
    assert_eq!(
        unpacked.unwrap().command.as_deref(),
        Some("/x/nautaz/bin/nautaz update setup")
    );
    assert_eq!(obstacle(Copy::Unknown).unwrap().code, "UPDATE_BY_HAND");
    let path = world.temp.0.join("closed");
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o555)).unwrap();
    assert!(!writable(&path));
    let closed = obstacle(Copy::Managed {
        root: path,
        variant: Variant::Light,
    });
    assert_eq!(closed.unwrap().code, "UPDATE_NO_PERMISSION");
}

fn message(world: &World) -> Vec<u8> {
    let envelope = world.shelf.release.lock().unwrap().clone();
    [format!("{}\n", envelope.len()).into_bytes(), envelope].concat()
}

#[test]
fn a09_the_privileged_step_believes_only_the_signature() {
    let mut world = World::new("0.12.0");
    let file = world.put("n.deb", b"package");
    world.file("linux-deb-x86_64", file);
    world.publish();
    let this = world.this(Copy::Deb {
        variant: Variant::Full,
    });
    let read = |bytes: &[u8]| deb::read_release(&this, &mut BufReader::new(bytes));
    let (version, file) = read(&message(&world)).unwrap();
    assert_eq!((version.as_str(), file.name.as_str()), ("0.12.0", "n.deb"));
    for bad in [
        &b""[..],
        b"-1\n",
        b"99999999999\n{}",
        b"/etc/passwd\n",
        b"2\n{}",
    ] {
        assert!(read(bad).is_err(), "{bad:?}");
    }
    let refused = |world: &World| read(&message(world)).unwrap_err().code;
    for old in ["0.11.0", "0.10.0"] {
        world.release.version = old.into();
        world.release.min_compatible_version = old.into();
        world.publish();
        assert_eq!(refused(&world), "UPDATE_DOWNGRADE", "{old}");
    }
    world.release.version = "0.12.0".into();
    world.key = generate().unwrap();
    world.publish();
    assert_eq!(refused(&world), "UNKNOWN_KEY");
    // And it is of no use to anybody but root.
    let nobody = deb::receive(&this, &mut BufReader::new(&b""[..])).unwrap_err();
    assert_eq!(nobody.code, "UPDATE_NEEDS_ROOT");
}

#[test]
#[cfg(target_os = "linux")]
fn e17_the_debian_package_is_the_last_thing_that_changes() {
    let mut world = World::new("0.12.0");
    let file = world.deb("0.12.0", "true");
    world.file("linux-deb-x86_64", file);
    world.engine();
    world.firefox();
    world.installed_engines(&["chromium", "firefox"], true);
    fs::create_dir(world.temp.0.join("app")).unwrap();
    std::os::unix::fs::symlink("versions/0.11.0", world.temp.0.join("app/current")).unwrap();
    // Everything is already downloaded, tested and installed for the user when root is asked,
    // and root gets the signed release and the package.
    let install = "0.12.0 engines install while 0.11.0\n";
    let tested = format!("health 0.12.0\n{install}{install}");
    let calls = AtomicU32::new(0);
    let root = |envelope: &[u8], package: &Path| {
        calls.fetch_add(1, Ordering::Relaxed);
        assert_eq!(world.log(), tested);
        assert_eq!(envelope, &world.shelf.release.lock().unwrap()[..]);
        assert!(package.ends_with("0.12.0/nautaz_0.12.0_amd64.deb"));
        Ok(())
    };
    world.update_deb(&root).unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let asked = world.asked();
    assert!(
        !asked.iter().any(|name| name.contains("runtime")),
        "{asked:?}"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn e17_what_fails_in_a_debian_update_fails_before_asking_for_permission() {
    let never = |_: &[u8], _: &Path| -> Result<()> { panic!("asked for permission") };
    let mut world = World::new("0.12.0");
    let file = world.deb("0.12.0", "echo no library >&2; exit 3");
    world.file("linux-deb-x86_64", file);
    world.engine();
    world.installed_engine(true);
    let error = world.update_deb(&never).unwrap_err();
    assert_eq!(error.code, "UPDATE_TEST_FAILED");
    assert!(error.message.contains("no library"), "{error}");

    let mut world = World::new("0.12.0");
    let file = world.deb("0.12.0", "true");
    world.file("linux-deb-x86_64", file);
    world.engine();
    world.installed_engine(true);
    fs::write(world.temp.0.join("refuse"), "").unwrap();
    let error = world.update_deb(&never).unwrap_err();
    assert_eq!(error.code, "UPDATE_TEST_FAILED");
    // Not a package.
    world.release.files.clear();
    let file = world.put("bad.deb", b"package");
    world.file("linux-deb-x86_64", file);
    let error = world.update_deb(&never).unwrap_err();
    assert_eq!(error.code, "UPDATE_PACKAGE_FAILED");
}

#[test]
fn a07_permission_is_asked_with_a_fixed_command_and_a_refusal_is_not_a_failure() {
    let temp = Temp::new();
    let pkexec = temp.0.join("pkexec");
    let package = temp.0.join("n.deb");
    fs::write(&package, vec![7_u8; 200_000]).unwrap();
    let got = temp.0.join("got");
    script(
        &pkexec,
        &format!(
            "echo \"$@\" >{0}.args\ncat >{0}\necho '{{}}'",
            got.display()
        ),
    );
    deb::send(&pkexec, b"release", &package).unwrap();
    let args = fs::read_to_string(temp.0.join("got.args")).unwrap();
    assert_eq!(args, "/usr/bin/nautaz update install-deb\n");
    let sent = fs::read(&got).unwrap();
    assert!(sent.starts_with(b"7\nrelease\x07"));
    assert_eq!(sent.len(), 9 + 200_000);
    // The person closed the dialog: the pipe breaks before everything is sent.
    script(&pkexec, "exit 126");
    let refused = deb::send(&pkexec, b"release", &package).unwrap_err();
    assert_eq!(refused.code, "CANCELLED");
    // sudo without the password ends with 1 and says nothing.
    script(&pkexec, "exit 1");
    let refused = deb::send(&pkexec, b"release", &package).unwrap_err();
    assert_eq!(refused.code, "CANCELLED");
    script(
        &pkexec,
        "cat >/dev/null\necho '{\"ok\":false,\"error\":{\"message\":\"apt: 100\"}}'\nexit 1",
    );
    let failed = deb::send(&pkexec, b"release", &package).unwrap_err();
    assert_eq!(failed.message, "apt: 100");
}

#[test]
fn a02_a_development_build_never_checks_by_itself() {
    let world = World::new("0.12.0");
    // This test runs from target/.
    assert!(watch::automatic(&world.this(Copy::Development)).is_some());
}

#[test]
fn a08_logs_opened_at_the_same_time_never_collide() {
    std::thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(|| (0..500).for_each(|_| drop(install::tempfile().unwrap())));
        }
    });
}
