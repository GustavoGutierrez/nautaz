use super::*;
use crate::testkit::Temp;
use std::os::unix::fs::PermissionsExt;

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn e13_the_folder_is_configurable() {
    let at = |pairs: &'static [(&str, &str)]| {
        default_root(&move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    };
    assert_eq!(
        at(&[("HOME", "/h")]),
        Some("/h/.local/share/nautaz/engines".into())
    );
    assert_eq!(
        at(&[("HOME", "/h"), ("XDG_DATA_HOME", "/d")]),
        Some("/d/nautaz/engines".into())
    );
    assert_eq!(
        at(&[("HOME", "/h"), ("XDG_DATA_HOME", "relative")]),
        Some("/h/.local/share/nautaz/engines".into())
    );
    assert_eq!(
        at(&[("XDG_DATA_HOME", "/d"), ("NAUTAZ_ENGINES_DIR", "/e")]),
        Some("/e".into())
    );
    assert_eq!(at(&[]), None);
}

#[test]
fn m09_a_folder_others_can_write_is_refused() {
    let temp = Temp::new("dir");
    let root = temp.0.join("engines");
    assert!(Store::open(&root).unwrap().is_none());
    let created = Store::create(&root).unwrap();
    let mode = std::fs::metadata(created.root())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o700);
    for mode in [0o777, 0o770, 0o702] {
        chmod(&root, mode);
        for result in [
            Store::open(&root).map(|_| ()),
            Store::create(&root).map(|_| ()),
        ] {
            let error = result.unwrap_err();
            assert_eq!(error.code, "ENGINES_DIR_INSECURE", "{mode:o}");
            assert!(error.message.contains("chmod"), "{error}");
        }
    }
    chmod(&root, 0o755);
    assert!(Store::open(&root).unwrap().is_some());
}

#[test]
fn m09_a_parent_anyone_can_rename_in_is_refused_unless_sticky() {
    let temp = Temp::new("parent");
    let parent = temp.0.join("shared");
    let root = parent.join("engines");
    Store::create(&root).unwrap();
    chmod(&parent, 0o777);
    assert_eq!(Store::open(&root).unwrap_err().code, "ENGINES_DIR_INSECURE");
    chmod(&parent, 0o1777);
    assert!(Store::open(&root).unwrap().is_some());
}

#[test]
fn m09_a_folder_of_another_user_is_refused_but_a_system_one_is_readable() {
    // `/usr` belongs to root and only root writes to it: readable, not a place to install.
    assert!(Store::open(Path::new("/usr")).unwrap().is_some());
    assert_eq!(
        Store::create(Path::new("/usr")).unwrap_err().code,
        "ENGINES_DIR_READ_ONLY"
    );
    // A file is not a folder.
    let temp = Temp::new("file");
    let file = temp.0.join("engines");
    std::fs::write(&file, "x").unwrap();
    assert_eq!(Store::open(&file).unwrap_err().code, "ENGINES_DIR_INSECURE");
}

#[test]
fn e05_a_path_the_loader_would_split_is_refused() {
    let temp = Temp::new("colon");
    let root = temp.0.join("a:b");
    assert_eq!(Store::create(&root).unwrap_err().code, "INVALID_ARGUMENT");
}

/// Spec 058 (C1): a child between `fork` and `exec` keeps a copy of the descriptor.
#[test]
fn c1_a_dropped_lock_is_free_while_a_copy_of_its_descriptor_is_open() {
    let temp = Temp::new("copies");
    let path = temp.0.join("engine.json");
    std::fs::write(&path, "{}").unwrap();
    let lease = lock_shared(&path).unwrap().unwrap();
    let _copy = lease.0.try_clone().unwrap();
    drop(lease);
    let removing = lock_exclusive(&path).unwrap().expect("free");
    let _copy = removing.0.try_clone().unwrap();
    drop(removing);
    assert!(lock_shared(&path).unwrap().is_some());
}

#[test]
fn m12_leases_exclude_removal_and_die_with_their_holder() {
    let temp = Temp::new("lease");
    std::fs::write(temp.0.join("engine.json"), "{}").unwrap();
    // A file and a folder alike.
    for path in [temp.0.join("engine.json"), temp.0.clone()] {
        let first = lock_shared(&path).unwrap().unwrap();
        let second = lock_shared(&path).unwrap().unwrap();
        assert!(lock_exclusive(&path).unwrap().is_none());
        drop(first);
        assert!(lock_exclusive(&path).unwrap().is_none());
        drop(second);
        let removing = lock_exclusive(&path).unwrap().unwrap();
        assert!(lock_shared(&path).unwrap().is_none());
        drop(removing);
        assert!(lock_shared(&path).unwrap().is_some());
    }
}
