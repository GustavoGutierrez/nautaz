use super::*;
use crate::descriptor::{ArchiveFormat, Role};
use crate::select::BuildState;
use crate::store;
use crate::testkit::{
    ADAPTER_BYTES, CREDITS, ENTRYPOINT, Entry, FIREFOX, LIBRARY, Make, Package as Signed,
    RUNTIME_BYTES, Temp, compress, file, host, package,
};
use std::cell::RefCell;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::panic::{AssertUnwindSafe, catch_unwind};

struct Fixture {
    temp: Temp,
    store: Store,
    phases: RefCell<Vec<Phase>>,
}

impl Fixture {
    fn new() -> Self {
        let temp = Temp::new("install");
        let store = Store::create(&temp.0.join("engines")).unwrap();
        Self {
            temp,
            store,
            phases: RefCell::default(),
        }
    }

    fn package(&self, build: &str) -> Signed {
        package(&self.temp.0, build)
    }

    fn inspect(&self, signed: &Signed) -> Result<Package> {
        inspect(&signed.envelope, &[signed.key.verifying_key()], &host())
    }

    fn with_env<T>(
        &self,
        health: &dyn Fn(&HealthTarget) -> Result<()>,
        free: Option<u64>,
        on_phase: &dyn Fn(Phase),
        run: impl FnOnce(&mut Environment<'_>) -> T,
    ) -> T {
        self.phases.borrow_mut().clear();
        run(&mut Environment {
            host: &host(),
            health,
            free_bytes: &|_| free,
            progress: &mut |phase, _| {
                self.phases.borrow_mut().push(phase);
                on_phase(phase);
            },
            now: 7,
        })
    }

    fn install_with(
        &self,
        signed: &Signed,
        health: &dyn Fn(&HealthTarget) -> Result<()>,
        free: Option<u64>,
        on_phase: &dyn Fn(Phase),
    ) -> Result<InstallReport> {
        let package = self.inspect(signed)?;
        self.with_env(health, free, on_phase, |env| {
            install(&self.store, &package, env)
        })
    }

    fn install(&self, signed: &Signed) -> Result<InstallReport> {
        self.install_with(signed, &|_| Ok(()), None, &|_| {})
    }

    /// Installs until `cut` starts, and stops there as a kill would: nothing is cleaned up.
    fn install_cut(&self, signed: &Signed, cut: Phase) {
        let cutting = |phase| assert!(phase != cut, "cut");
        let died = catch_unwind(AssertUnwindSafe(|| {
            let _ = self.install_with(signed, &|_| Ok(()), None, &cutting);
        }));
        assert!(died.is_err(), "{cut:?}");
    }

    fn rollback(&self, health: &dyn Fn(&HealthTarget) -> Result<()>) -> Result<InstallReport> {
        self.with_env(health, None, &|_| {}, |env| {
            rollback(&self.store, "chromium", env)
        })
    }

    fn remove(&self, build: Option<&str>) -> Result<RemoveReport> {
        remove(&self.store, "chromium", build, &mut || {})
    }

    fn active(&self) -> Option<String> {
        self.store
            .registry()
            .unwrap()
            .engines
            .get("chromium")
            .and_then(|engine| engine.active.clone())
    }

    fn record(&self, build: &str) -> BuildRecord {
        self.store.registry().unwrap().engines["chromium"].builds[build].clone()
    }

    fn dir(&self, build: &str) -> PathBuf {
        self.store.build_dir("chromium", "linux-x86_64", build)
    }

    fn part(&self, build: &str, role: Role) -> PathBuf {
        let descriptor = self
            .store
            .descriptor(&self.dir(build), &self.record(build))
            .unwrap();
        self.store.component_dir(&descriptor.component(role).id())
    }

    fn verify(&self, build: &str) -> std::result::Result<(), &'static str> {
        self.store
            .verify(&self.dir(build), &self.record(build))
            .map(|_| ())
            .map_err(|error| error.code)
    }

    /// What a base would find selectable, as `(build, ready)`.
    fn builds(&self) -> Vec<(String, bool)> {
        self.store
            .candidates(&host())
            .unwrap()
            .into_iter()
            .map(|c| (c.build_id, c.state == BuildState::Ready))
            .collect()
    }

    /// Folder names of the stored components with this role.
    fn stored(&self, role: Role) -> Vec<String> {
        let dir = self.store.root().join("components");
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with(role.as_str()))
            .collect()
    }

    fn leftovers(&self) -> usize {
        std::fs::read_dir(self.store.root().join(".staging")).map_or(0, |dir| dir.count())
    }
}

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

fn failing(_: &HealthTarget) -> Result<()> {
    Err(EngineError::new("ENGINE_HEALTHCHECK_FAILED", "page"))
}

/// Everything that changes if a file is written, replaced or relinked.
fn stamp(path: &Path) -> (u64, u64, i64, i64, i64) {
    let m = std::fs::metadata(path).unwrap();
    (m.dev(), m.ino(), m.mtime_nsec(), m.ctime(), m.ctime_nsec())
}

#[test]
fn m09_a_verified_pair_is_tested_before_it_is_active_and_ends_read_only() {
    let fixture = Fixture::new();
    let signed = fixture.package("a");
    let report = fixture
        .install_with(
            &signed,
            &|target| {
                assert_eq!(fixture.active(), None, "not active while being tested");
                assert!(target.entrypoint.starts_with(fixture.store.root()));
                assert_eq!(std::fs::read(&target.entrypoint).unwrap(), b"engine-a");
                let library = target.runtime.join("libcef.so");
                assert_eq!(std::fs::read(library).unwrap(), b"library");
                // An engine that writes next to its executable already finds it sealed.
                let beside = target.entrypoint.with_file_name("extensions");
                assert!(std::fs::create_dir(beside).is_err());
                assert!(std::fs::create_dir(target.runtime.join("x")).is_err());
                std::fs::write(target.work.join("profile"), "x").unwrap();
                Ok(())
            },
            None,
            &|_| {},
        )
        .unwrap();
    assert_eq!(report.outcome, Outcome::Installed);
    assert_eq!((report.build_id.as_str(), report.previous), ("a", None));
    assert_eq!(
        *fixture.phases.borrow(),
        [
            Phase::Verifying,
            Phase::Extracting,
            Phase::Testing,
            Phase::Activating,
            Phase::Registering,
            Phase::Cleaning
        ]
    );
    let (runtime, adapter) = (
        fixture.part("a", Role::Runtime),
        fixture.part("a", Role::Adapter),
    );
    // Modes come from the descriptor, never from the archive (which said 6777).
    assert_eq!(mode(&adapter.join(ENTRYPOINT)), 0o555);
    assert_eq!(mode(&runtime.join(LIBRARY)), 0o444);
    for folder in [
        &fixture.dir("a"),
        &runtime,
        &runtime.join("lib"),
        &adapter.join("share"),
    ] {
        assert_eq!(mode(folder), 0o555, "{folder:?}");
    }
    assert_eq!(fixture.builds(), [("a".to_string(), true)]);
    assert_eq!(fixture.leftovers(), 0);
    let record = fixture.record("a");
    assert_eq!(
        (record.installed_at, record.size_bytes),
        (7, RUNTIME_BYTES + ADAPTER_BYTES)
    );
    assert_eq!(fixture.verify("a"), Ok(()));
}

#[test]
fn e08_an_update_with_the_same_runtime_needs_only_the_adapter() {
    let fixture = Fixture::new();
    let first = fixture.install(&fixture.package("a")).unwrap();
    let runtime = fixture.part("a", Role::Runtime);
    let library = runtime.join(LIBRARY);
    let before = (stamp(&library), stamp(&runtime));
    assert!(first.components.iter().all(|part| !part.reused));

    let next = fixture.package("b");
    std::fs::remove_file(&next.runtime).unwrap();
    let report = fixture
        .install_with(
            &next,
            // The exact pair: the new adapter with the runtime that is already installed.
            &|target| {
                assert_eq!(std::fs::read(&target.entrypoint).unwrap(), b"engine-b");
                assert_eq!(target.runtime, runtime.join("lib"));
                Ok(())
            },
            // Room for the adapter only.
            Some(ADAPTER_BYTES),
            &|_| {},
        )
        .unwrap();
    assert_eq!(report.previous.as_deref(), Some("a"));
    let reused: Vec<_> = report
        .components
        .iter()
        .map(|part| (part.role, part.reused))
        .collect();
    assert_eq!(reused, [(Role::Runtime, true), (Role::Adapter, false)]);
    assert_eq!((stamp(&library), stamp(&runtime)), before, "not rewritten");
    assert_eq!(fixture.stored(Role::Runtime).len(), 1, "stored once");
    assert_eq!(fixture.stored(Role::Adapter).len(), 2);
    assert_eq!((fixture.verify("a"), fixture.verify("b")), (Ok(()), Ok(())));
}

#[test]
fn e08_an_adapter_without_its_runtime_is_refused_naming_it() {
    let fixture = Fixture::new();
    let signed = fixture.package("a");
    std::fs::remove_file(&signed.runtime).unwrap();
    let error = fixture.install(&signed).unwrap_err();
    assert_eq!(error.code, "ENGINE_RUNTIME_MISSING");
    let package = fixture.inspect(&signed).unwrap();
    let wanted = package.verified.descriptor.component(Role::Runtime).clone();
    for part in [&wanted.id(), &wanted.archive.file, &host().chromium_version] {
        assert!(error.message.contains(part), "{part}: {error}");
    }
    // The question to the user comes after knowing this.
    assert_eq!(
        plan(Some(&fixture.store), &package).unwrap_err().code,
        "ENGINE_RUNTIME_MISSING"
    );
    assert_eq!(
        plan(None, &package).unwrap_err().code,
        "ENGINE_RUNTIME_MISSING"
    );
    assert!(fixture.builds().is_empty());
    // The adapter itself cannot be left out.
    let signed = fixture.package("b");
    std::fs::remove_file(&signed.adapter).unwrap();
    assert_eq!(
        fixture.install(&signed).unwrap_err().code,
        "ENGINE_PACKAGE_UNREADABLE"
    );
}

#[test]
fn e08_a_runtime_of_the_same_version_with_other_content_is_not_accepted() {
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    let mut other = Make::new("b");
    other.library = b"LIBRARY";
    let other = other.write(&fixture.temp.0);
    let archive = std::fs::read(&other.runtime).unwrap();
    std::fs::remove_file(&other.runtime).unwrap();
    // Same version string, trusted signature: the installed one still does not do.
    let error = fixture.install(&other).unwrap_err();
    assert_eq!(error.code, "ENGINE_RUNTIME_MISSING");
    assert!(
        error.message.contains(&fixture.stored(Role::Runtime)[0]),
        "says which one is installed: {error}"
    );
    // Nor does the archive of the first one under the expected name.
    std::fs::copy(fixture.package("a").runtime, &other.runtime).unwrap();
    assert_eq!(
        fixture.install(&other).unwrap_err().code,
        "ENGINE_HASH_MISMATCH"
    );
    assert_eq!(fixture.active().as_deref(), Some("a"));
    // With its own runtime both are kept, one per pair.
    std::fs::write(&other.runtime, archive).unwrap();
    fixture.install(&other).unwrap();
    assert_eq!(fixture.stored(Role::Runtime).len(), 2);
}

#[test]
fn e08_an_installed_runtime_is_checked_in_full_before_being_reused() {
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    let library = fixture.part("a", Role::Runtime).join(LIBRARY);
    chmod(&library, 0o644);
    std::fs::write(&library, "LIBRARY").unwrap();
    let next = fixture.package("b");
    let archive = std::fs::read(&next.runtime).unwrap();
    std::fs::remove_file(&next.runtime).unwrap();
    let error = fixture.install(&next).unwrap_err();
    assert_eq!(error.code, "ENGINE_RUNTIME_MISSING");
    assert!(error.message.contains("damaged"), "{error}");
    // With its archive the damaged copy is replaced, unless something runs on it.
    std::fs::write(&next.runtime, archive).unwrap();
    let running = store::lock_shared(&fixture.part("a", Role::Runtime))
        .unwrap()
        .unwrap();
    assert_eq!(fixture.install(&next).unwrap_err().code, "ENGINE_IN_USE");
    assert_eq!(
        *fixture.phases.borrow(),
        [Phase::Verifying],
        "known at once"
    );
    assert_eq!(fixture.active().as_deref(), Some("a"));
    drop(running);
    fixture.install(&next).unwrap();
    assert_eq!((fixture.verify("a"), fixture.verify("b")), (Ok(()), Ok(())));
}

#[test]
fn e08_a_shared_runtime_is_removed_with_the_last_adapter_that_needs_it() {
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    fixture.install(&fixture.package("b")).unwrap();
    // The other pair running on the same runtime does not stop removing this one.
    let running = store::lock_shared(&fixture.part("b", Role::Runtime)).unwrap();
    let report = fixture.remove(Some("a")).unwrap();
    assert_eq!(report.freed_bytes, ADAPTER_BYTES);
    assert_eq!(fixture.stored(Role::Runtime).len(), 1);
    assert_eq!(fixture.stored(Role::Adapter).len(), 1);
    assert_eq!(fixture.verify("b"), Ok(()));
    drop(running);
    let report = fixture.remove(None).unwrap();
    assert_eq!(report.freed_bytes, RUNTIME_BYTES + ADAPTER_BYTES);
    assert!(fixture.stored(Role::Runtime).is_empty() && fixture.stored(Role::Adapter).is_empty());
}

#[test]
fn e08_a_running_engine_locks_both_parts_and_a_leftover_goes_when_it_ends() {
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    let descriptor = fixture
        .store
        .descriptor(&fixture.dir("a"), &fixture.record("a"))
        .unwrap();
    let lease = fixture
        .store
        .lease(&fixture.dir("a"), &descriptor)
        .unwrap()
        .unwrap();
    for path in [
        fixture.dir("a").join(DESCRIPTOR_FILE),
        fixture.part("a", Role::Runtime),
        fixture.part("a", Role::Adapter),
    ] {
        assert!(store::lock_exclusive(&path).unwrap().is_none(), "{path:?}");
    }
    assert_eq!(fixture.remove(None).unwrap_err().code, "ENGINE_IN_USE");
    // Forgotten by the registry while it runs (edited by hand): the files stay until the
    // engine ends, and the next operation takes them.
    let runtime = fixture.part("a", Role::Runtime);
    let mut registry = fixture.store.registry().unwrap();
    registry.forget("chromium", "a");
    registry.save(&fixture.store.registry_path()).unwrap();
    assert_eq!(
        fixture.remove(None).unwrap_err().code,
        "ENGINE_NOT_INSTALLED"
    );
    assert!(runtime.exists() && fixture.dir("a").exists());
    drop(lease);
    assert_eq!(
        fixture.remove(None).unwrap_err().code,
        "ENGINE_NOT_INSTALLED"
    );
    assert!(!runtime.exists() && !fixture.dir("a").exists());
}

#[test]
fn e08_rollback_goes_back_to_the_previous_pair_after_testing_it() {
    let fixture = Fixture::new();
    assert_eq!(
        fixture.rollback(&|_| Ok(())).unwrap_err().code,
        "ENGINE_NOT_INSTALLED"
    );
    fixture.install(&fixture.package("a")).unwrap();
    assert_eq!(
        fixture.rollback(&|_| Ok(())).unwrap_err().code,
        "ENGINE_NO_PREVIOUS"
    );
    fixture.install(&fixture.package("b")).unwrap();
    assert_eq!(
        fixture.rollback(&failing).unwrap_err().code,
        "ENGINE_HEALTHCHECK_FAILED"
    );
    assert_eq!(fixture.active().as_deref(), Some("b"));
    let report = fixture
        .rollback(&|target| {
            assert_eq!(std::fs::read(&target.entrypoint).unwrap(), b"engine-a");
            Ok(())
        })
        .unwrap();
    assert_eq!(report.outcome, Outcome::RolledBack);
    assert_eq!(
        (report.build_id.as_str(), report.previous.as_deref()),
        ("a", Some("b"))
    );
    assert_eq!(fixture.active().as_deref(), Some("a"));
    // Again: forward.
    fixture.rollback(&|_| Ok(())).unwrap();
    assert_eq!(fixture.active().as_deref(), Some("b"));
    // A damaged previous pair is not one to go back to.
    let adapter = fixture.part("a", Role::Adapter);
    chmod(&adapter.join("bin"), 0o755);
    std::fs::remove_file(adapter.join(ENTRYPOINT)).unwrap();
    assert_eq!(
        fixture.rollback(&|_| Ok(())).unwrap_err().code,
        "ENGINE_INCOMPLETE"
    );
    assert_eq!(fixture.active().as_deref(), Some("b"));
}

#[test]
fn e08_rollback_refuses_the_pair_of_another_nautaz() {
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    let newer = Host {
        nautaz_version: "0.11.0".into(),
        ..host()
    };
    let mut make = Make::new("b");
    make.edit = &|descriptor| descriptor.nautaz_version = "0.11.0".into();
    let next = make.write(&fixture.temp.0);
    let package = inspect(&next.envelope, &[next.key.verifying_key()], &newer).unwrap();
    let mut env = Environment {
        host: &newer,
        health: &|_| Ok(()),
        free_bytes: &|_| None,
        progress: &mut |_, _| {},
        now: 1,
    };
    install(&fixture.store, &package, &mut env).unwrap();
    let error = rollback(&fixture.store, "chromium", &mut env).unwrap_err();
    assert_eq!(error.code, "ENGINE_VERSION_MISMATCH");
    // The old base finds its own pair by itself, and can make it the active one.
    assert_eq!(
        fixture.builds(),
        [("a".to_string(), true), ("b".to_string(), false)]
    );
    fixture.rollback(&|_| Ok(())).unwrap();
    assert_eq!(fixture.active().as_deref(), Some("a"));
}

#[test]
fn a08_an_update_that_did_not_finish_never_costs_this_base_its_engine() {
    let fixture = Fixture::new();
    let prepared_by = |version: &'static str, build: &str| {
        let next = Host {
            nautaz_version: version.into(),
            ..host()
        };
        let edit = |descriptor: &mut crate::descriptor::Descriptor| {
            descriptor.nautaz_version = version.into();
        };
        let mut make = Make::new(build);
        make.edit = &edit;
        let signed = make.write(&fixture.temp.0);
        let package = inspect(&signed.envelope, &[signed.key.verifying_key()], &next).unwrap();
        let mut env = Environment {
            host: &next,
            health: &|_| Ok(()),
            free_bytes: &|_| None,
            progress: &mut |_, _| {},
            now: 1,
        };
        install(&fixture.store, &package, &mut env).unwrap();
    };
    fixture.install(&fixture.package("ours")).unwrap();
    assert!(!align(&fixture.store, "chromium", &host()).unwrap());
    // The base was never switched to 0.11.0, and then 0.12.0 comes out.
    prepared_by("0.11.0", "next");
    assert!(align(&fixture.store, "chromium", &host()).unwrap());
    assert_eq!(fixture.active().as_deref(), Some("ours"));
    prepared_by("0.12.0", "later");
    let builds = fixture.builds();
    assert_eq!(
        builds,
        [("later".to_string(), false), ("ours".to_string(), true)]
    );
}

#[test]
fn m08_an_unsigned_or_foreign_package_is_refused() {
    let fixture = Fixture::new();
    let signed = fixture.package("a");
    let mut other = Make::new("b");
    other.library = b"LIBRARY";
    let other = other.write(&fixture.temp.0);
    let check = |envelope: &Path, key: &ed25519_dalek::SigningKey| {
        inspect(envelope, &[key.verifying_key()], &host())
            .unwrap_err()
            .code
    };
    assert_eq!(
        check(&signed.envelope, &other.key),
        "ENGINE_SIGNATURE_INVALID"
    );
    let missing = fixture.temp.0.join("none.signed.json");
    assert_eq!(check(&missing, &signed.key), "ENGINE_SIGNATURE_INVALID");
    // An archive is not a descriptor.
    assert_eq!(
        check(&signed.adapter, &signed.key),
        "ENGINE_SIGNATURE_INVALID"
    );
    // Each archive of one package with the descriptor of another.
    for (from, to) in [
        (&signed.runtime, &other.runtime),
        (&signed.adapter, &other.adapter),
    ] {
        let original = std::fs::read(to).unwrap();
        std::fs::copy(from, to).unwrap();
        assert_eq!(
            fixture.install(&other).unwrap_err().code,
            "ENGINE_HASH_MISMATCH"
        );
        std::fs::write(to, original).unwrap();
    }
    assert!(fixture.builds().is_empty());
}

#[test]
fn m09_an_altered_or_truncated_archive_is_refused_before_extracting() {
    let fixture = Fixture::new();
    let signed = fixture.package("a");
    for archive in [&signed.runtime, &signed.adapter] {
        let good = std::fs::read(archive).unwrap();
        let mut altered = good.clone();
        let middle = altered.len() / 2;
        altered[middle] ^= 1;
        for bytes in [&altered[..], &good[..good.len() - 1], &[]] {
            std::fs::write(archive, bytes).unwrap();
            assert_eq!(
                fixture.install(&signed).unwrap_err().code,
                "ENGINE_HASH_MISMATCH"
            );
            assert_eq!(*fixture.phases.borrow(), [Phase::Verifying]);
            assert!(fixture.builds().is_empty());
            assert_eq!(fixture.leftovers(), 0);
        }
        std::fs::write(archive, good).unwrap();
    }
}

#[test]
fn m09_a_signed_archive_still_cannot_escape_or_bring_anything_unlisted() {
    let library = || file(LIBRARY, b"library");
    let credits = || file(CREDITS, b"credits");
    let evil = |name: &str| vec![file(name, b"x"), library(), credits()];
    let cases: Vec<(&str, Vec<Entry>)> = vec![
        ("parent", evil("../evil")),
        ("absolute", evil("/tmp/nautaz-evil")),
        ("unlisted", evil("lib/extra")),
        (
            "symlink",
            vec![Entry::Symlink("lib", "/tmp"), library(), credits()],
        ),
        (
            "listed-symlink",
            vec![Entry::Symlink(LIBRARY, "/etc/passwd"), credits()],
        ),
        (
            "hardlink",
            vec![Entry::Hardlink(LIBRARY, "/etc/passwd"), credits()],
        ),
        ("fifo", vec![Entry::Fifo(LIBRARY), credits()]),
        (
            "unlisted-dir",
            vec![Entry::Dir("other/"), library(), credits()],
        ),
        ("twice", vec![library(), library(), credits()]),
        ("missing", vec![library()]),
        (
            "bigger",
            vec![file(LIBRARY, b"library and more"), credits()],
        ),
        ("changed", vec![file(LIBRARY, b"LIBRARY"), credits()]),
    ];
    let install = |fixture: &Fixture, entries| {
        let mut make = Make::new("a");
        make.runtime_entries = Some(entries);
        fixture.install(&make.write(&fixture.temp.0))
    };
    for (name, entries) in cases {
        let fixture = Fixture::new();
        let error = install(&fixture, entries).unwrap_err();
        let expected = if name == "changed" {
            "ENGINE_HASH_MISMATCH"
        } else {
            "ENGINE_PACKAGE_INVALID"
        };
        assert_eq!(error.code, expected, "{name}: {error}");
        assert!(fixture.builds().is_empty(), "{name}");
        assert!(fixture.stored(Role::Runtime).is_empty(), "{name}");
        assert_eq!(fixture.leftovers(), 0, "{name}");
        assert!(!fixture.temp.0.join("evil").exists() && !Path::new("/tmp/nautaz-evil").exists());
    }
    // Folder entries of listed files are harmless.
    let entries = vec![
        Entry::Dir("lib/"),
        Entry::Dir("share"),
        library(),
        credits(),
    ];
    install(&Fixture::new(), entries).unwrap();
}

#[test]
fn e05_another_version_is_refused_naming_both_without_touching_the_archives() {
    let fixture = Fixture::new();
    let mut make = Make::new("a");
    make.edit = &|d| d.nautaz_version = "9.9.9".into();
    let signed = make.write(&fixture.temp.0);
    std::fs::remove_file(&signed.runtime).unwrap();
    std::fs::remove_file(&signed.adapter).unwrap();
    let error = fixture.inspect(&signed).unwrap_err();
    assert_eq!(error.code, "ENGINE_VERSION_MISMATCH");
    assert!(
        error.message.contains("9.9.9") && error.message.contains("0.10.0"),
        "{error}"
    );
    let mut make = Make::new("b");
    make.edit = &|d| d.platform = "linux-aarch64".into();
    assert_eq!(
        fixture
            .inspect(&make.write(&fixture.temp.0))
            .unwrap_err()
            .code,
        "ENGINE_PLATFORM_UNSUPPORTED"
    );
}

#[test]
fn m10_not_enough_space_is_known_before_extracting() {
    let fixture = Fixture::new();
    let error = fixture
        .install_with(
            &fixture.package("a"),
            &|_| Ok(()),
            Some(RUNTIME_BYTES + ADAPTER_BYTES - 1),
            &|_| {},
        )
        .unwrap_err();
    assert_eq!(error.code, "ENGINE_DISK_FULL");
    assert!(!fixture.phases.borrow().contains(&Phase::Extracting));
}

#[test]
fn m09_a_failed_health_check_keeps_the_previous_pair() {
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    let mut other = Make::new("c");
    other.library = b"LIBRARY";
    for next in [fixture.package("b"), other.write(&fixture.temp.0)] {
        let error = fixture
            .install_with(&next, &failing, None, &|_| {})
            .unwrap_err();
        assert_eq!(error.code, "ENGINE_HEALTHCHECK_FAILED");
        assert_eq!(fixture.active().as_deref(), Some("a"));
        assert_eq!(fixture.builds(), [("a".to_string(), true)]);
        assert_eq!(fixture.verify("a"), Ok(()));
        assert_eq!(fixture.stored(Role::Runtime).len(), 1);
        assert_eq!(fixture.stored(Role::Adapter).len(), 1);
        assert_eq!(fixture.leftovers(), 0);
    }
}

#[test]
fn m09_a_failure_halfway_through_the_move_leaves_nothing_of_the_new_pair() {
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    let mut next = Make::new("b");
    next.library = b"LIBRARY";
    let next = next.write(&fixture.temp.0);
    // Both components can be moved, but not the folder that pairs them.
    let builds = fixture.dir("a").parent().unwrap().to_path_buf();
    chmod(&builds, 0o555);
    assert_eq!(fixture.install(&next).unwrap_err().code, "ENGINE_IO");
    chmod(&builds, 0o700);
    assert_eq!(fixture.active().as_deref(), Some("a"));
    assert_eq!(fixture.verify("a"), Ok(()));
    assert_eq!(fixture.stored(Role::Runtime).len(), 1);
    assert_eq!(fixture.stored(Role::Adapter).len(), 1);
    fixture.install(&next).unwrap();
}

#[test]
fn m09_a_cut_in_any_phase_keeps_the_previous_pair_and_is_recovered() {
    for library in [&b"library"[..], b"LIBRARY"] {
        for cut in [
            Phase::Verifying,
            Phase::Extracting,
            Phase::Testing,
            Phase::Activating,
            Phase::Registering,
        ] {
            let fixture = Fixture::new();
            fixture.install(&fixture.package("a")).unwrap();
            let mut next = Make::new("b");
            next.library = library;
            let next = next.write(&fixture.temp.0);
            fixture.install_cut(&next, cut);
            assert_eq!(fixture.active().as_deref(), Some("a"), "{cut:?}");
            assert_eq!(fixture.builds(), [("a".to_string(), true)], "{cut:?}");
            assert_eq!(fixture.verify("a"), Ok(()), "{cut:?}");
            // The same install then works and leaves nothing behind.
            let report = fixture.install(&next).unwrap();
            assert_eq!(report.previous.as_deref(), Some("a"), "{cut:?}");
            assert_eq!(fixture.leftovers(), 0, "{cut:?}");
            assert_eq!(fixture.stored(Role::Adapter).len(), 2, "{cut:?}");
        }
    }
    // Right after the registry was replaced, the new pair is simply installed.
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    fixture.install_cut(&fixture.package("b"), Phase::Cleaning);
    assert_eq!(fixture.active().as_deref(), Some("b"));
}

#[test]
fn m09_what_a_cut_left_unregistered_is_swept_by_the_next_operation() {
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    let mut next = Make::new("b");
    next.library = b"LIBRARY";
    fixture.install_cut(&next.write(&fixture.temp.0), Phase::Registering);
    assert!(fixture.dir("b").exists());
    assert_eq!(fixture.stored(Role::Runtime).len(), 2);
    // Something that is not a build or a component is left alone.
    let foreign = [
        fixture.dir("notes"),
        fixture.store.component_dir("runtime-notes"),
    ];
    for dir in &foreign {
        std::fs::create_dir(dir).unwrap();
    }
    fixture.install(&fixture.package("c")).unwrap();
    assert!(!fixture.dir("b").exists());
    assert_eq!(fixture.stored(Role::Adapter).len(), 2);
    let runtimes = fixture.stored(Role::Runtime);
    assert_eq!(
        runtimes.len(),
        2,
        "the shared one and the notes: {runtimes:?}"
    );
    fixture.remove(None).unwrap();
    assert!(foreign.iter().all(|dir| dir.exists()));
}

#[test]
fn e08_an_update_keeps_the_previous_pair_and_drops_older_ones_not_in_use() {
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    fixture.install(&fixture.package("b")).unwrap();
    // `a` keeps running while two more versions arrive.
    let running = store::lock_shared(&fixture.dir("a").join(DESCRIPTOR_FILE))
        .unwrap()
        .unwrap();
    let report = fixture.install(&fixture.package("c")).unwrap();
    assert_eq!(report.previous.as_deref(), Some("b"));
    assert!(report.removed.is_empty(), "a build in use is kept");
    drop(running);
    let report = fixture.install(&fixture.package("d")).unwrap();
    assert_eq!(report.removed, ["a", "b"]);
    assert!(!fixture.dir("a").exists());
    let ids: Vec<String> = fixture.builds().into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["c", "d"]);
    assert_eq!(fixture.stored(Role::Adapter).len(), 2);
}

#[test]
fn m09_installing_the_same_build_again_is_the_same_result() {
    let fixture = Fixture::new();
    let a = fixture.package("a");
    fixture.install(&a).unwrap();
    // Its archives are not needed any more.
    std::fs::remove_file(&a.runtime).unwrap();
    std::fs::remove_file(&a.adapter).unwrap();
    let again = fixture.install(&a).unwrap();
    assert_eq!(again.outcome, Outcome::AlreadyInstalled);
    assert!(!fixture.phases.borrow().contains(&Phase::Extracting));
    fixture.install(&fixture.package("b")).unwrap();
    // Whatever becomes active is tested first.
    assert_eq!(
        fixture
            .install_with(&a, &failing, None, &|_| {})
            .unwrap_err()
            .code,
        "ENGINE_HEALTHCHECK_FAILED"
    );
    assert_eq!(fixture.active().as_deref(), Some("b"));
    let back = fixture.install(&a).unwrap();
    assert_eq!(back.outcome, Outcome::Activated);
    assert_eq!(fixture.active().as_deref(), Some("a"));
}

#[test]
fn m12_a_damaged_build_is_detected_and_reinstalled() {
    let fixture = Fixture::new();
    let a = fixture.package("a");
    fixture.install(&a).unwrap();
    let library = fixture.part("a", Role::Runtime).join(LIBRARY);
    // Same size, other content: only the full check sees it.
    chmod(&library, 0o644);
    std::fs::write(&library, "LIBRARY").unwrap();
    assert_eq!(fixture.builds(), [("a".to_string(), true)]);
    assert_eq!(fixture.verify("a"), Err("ENGINE_HASH_MISMATCH"));
    // So the one who downloads knows which part to ask for again.
    let intact = |role| {
        let part = fixture.part("a", role);
        let id = part.file_name().unwrap().to_str().unwrap();
        fixture.store.component_intact(id)
    };
    assert!(!intact(Role::Runtime) && intact(Role::Adapter));
    assert!(!fixture.store.component_intact("runtime-none"));
    assert_eq!(fixture.install(&a).unwrap().outcome, Outcome::Installed);
    assert_eq!(fixture.verify("a"), Ok(()));
    // A file that was not in the package.
    chmod(library.parent().unwrap(), 0o755);
    std::fs::write(library.with_file_name("extra.so"), "x").unwrap();
    assert_eq!(fixture.verify("a"), Err("ENGINE_HASH_MISMATCH"));
    std::fs::remove_file(library.with_file_name("extra.so")).unwrap();
    // A missing file makes the build unselectable without hashing anything.
    std::fs::remove_file(&library).unwrap();
    assert_eq!(fixture.builds(), [("a".to_string(), false)]);
    assert_eq!(fixture.verify("a"), Err("ENGINE_INCOMPLETE"));
    // A descriptor that is not the one that was verified.
    fixture.install(&a).unwrap();
    let dir = fixture.dir("a");
    chmod(&dir, 0o755);
    let descriptor = dir.join(DESCRIPTOR_FILE);
    chmod(&descriptor, 0o644);
    let text = std::fs::read_to_string(&descriptor).unwrap();
    std::fs::write(&descriptor, text.replace("154.0.34", "154.0.35")).unwrap();
    assert_eq!(fixture.builds(), [("a".to_string(), false)]);
    fixture.install(&a).unwrap();
    assert_eq!(fixture.verify("a"), Ok(()));
}

#[test]
fn m12_remove_refuses_a_build_in_use_and_can_remove_the_last_engine() {
    let fixture = Fixture::new();
    fixture.install(&fixture.package("a")).unwrap();
    fixture.install(&fixture.package("b")).unwrap();
    let running = store::lock_shared(&fixture.dir("a").join(DESCRIPTOR_FILE))
        .unwrap()
        .unwrap();
    // All or nothing: `b` is free, but it stays too.
    let error = fixture.remove(None).unwrap_err();
    assert_eq!(error.code, "ENGINE_IN_USE");
    assert_eq!(fixture.builds().len(), 2);
    let report = fixture.remove(Some("b")).unwrap();
    assert_eq!(report.active.as_deref(), Some("a"));
    drop(running);
    assert_eq!(
        fixture.remove(Some("zz")).unwrap_err().code,
        "ENGINE_NOT_INSTALLED"
    );
    let report = fixture.remove(None).unwrap();
    assert_eq!(
        (report.removed, report.active),
        (vec!["a".to_string()], None)
    );
    assert!(!fixture.dir("a").exists());
    assert!(fixture.builds().is_empty());
    assert_eq!(
        fixture.remove(None).unwrap_err().code,
        "ENGINE_NOT_INSTALLED"
    );
}

#[test]
fn m16_an_unmodified_firefox_installs_from_its_xz_archive() {
    let fixture = Fixture::new();
    let signed = Make::firefox("f").write(&fixture.temp.0);
    let seen = RefCell::new(None);
    let health = |target: &HealthTarget| {
        assert!(target.runtime.join("firefox/firefox").is_file());
        *seen.borrow_mut() = Some(target.engine.clone());
        Ok(())
    };
    let report = fixture
        .install_with(&signed, &health, None, &|_| {})
        .unwrap();
    assert_eq!((&*report.engine, &*report.build_id), ("firefox", "f"));
    // What the executor has to say, not the name of the folder.
    assert_eq!(seen.borrow().as_ref().unwrap().build, "20261218144139");
    let listed = crate::handoff::executors(&fixture.store, &host()).unwrap();
    assert_eq!((listed.len(), &*listed[0].build), (1, "f"));
    let prepared =
        crate::handoff::prepare_executor(&fixture.store, &host(), listed[0].name, "f").unwrap();
    assert_eq!(prepared.identity.build, "20261218144139");
    assert!(prepared.runtime.join("firefox/firefox").is_file());
}

#[test]
fn m09_an_xz_archive_obeys_the_same_rules() {
    let binary = || file(FIREFOX, b"library");
    let other = || file("firefox/omni.ja", b"content");
    let install = |entries: Vec<Entry>, format: Option<ArchiveFormat>| {
        let fixture = Fixture::new();
        let mut make = Make::firefox("f");
        make.runtime_entries = Some(entries);
        make.runtime_format = format;
        let result = fixture.install(&make.write(&fixture.temp.0));
        assert_eq!(fixture.leftovers(), 0);
        assert_eq!(fixture.builds().is_empty(), result.is_err());
        result.map_err(|error| error.code)
    };
    assert!(install(vec![binary(), other()], None).is_ok());
    for entries in [
        vec![file("../evil", b"x"), binary(), other()],
        vec![file("firefox/extra", b"x"), binary(), other()],
        vec![Entry::Symlink(FIREFOX, "/bin/sh"), other()],
        vec![binary()],
    ] {
        assert_eq!(
            install(entries, None).unwrap_err(),
            "ENGINE_PACKAGE_INVALID"
        );
    }
    // The format is the declared one: the content is never guessed.
    let gzip = install(vec![binary(), other()], Some(ArchiveFormat::TarGz));
    assert_eq!(gzip.unwrap_err(), "ENGINE_PACKAGE_INVALID");
}

#[test]
fn m09_an_xz_dictionary_cannot_take_the_memory() {
    let read = |dictionary: u32| {
        let bytes = compress(ArchiveFormat::TarXz, b"text", dictionary);
        let mut text = String::new();
        decompress(ArchiveFormat::TarXz, &bytes[..])
            .read_to_string(&mut text)
            .map(|_| text)
    };
    assert_eq!(read(MAX_XZ_DICTIONARY).unwrap(), "text");
    assert!(read(MAX_XZ_DICTIONARY * 2).is_err());
}
