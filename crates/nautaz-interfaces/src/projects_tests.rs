use super::*;
use crate::reports::tests::Temp;

const FEATURE: &str = "Feature: Login\n  Scenario: one\n    Given the fixture app at \"/\"\n    When I fill \"Password\" with secret \"shop pass\"\n";

fn shop(temp: &Temp) -> PathBuf {
    temp.write("shop/features/login.feature", FEATURE);
    temp.write(
        "shop/nautaz.project.json",
        r#"{"schema":"nautaz.project/v1","name":"shop","baseUrl":"http://user:pw@localhost:1/?token=abc",
            "suites":[{"id":"login","features":["features/login.feature"]}],"viewports":["mobile","desktop"]}"#,
    )
}

fn saved(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn n07_only_the_path_the_name_and_the_last_use_are_kept() {
    let temp = Temp::new();
    let profile = shop(&temp);
    let file = temp.0.join("config/projects.json");
    let added = add(&file, &temp.0.join("shop"), None).unwrap();
    assert_eq!(
        (&added["added"], &added["valid"], &added["name"]),
        (&json!(true), &json!(true), &json!("shop"))
    );
    let shown = profile.to_str().unwrap();
    assert_eq!(
        saved(&file),
        json!({"schema": PROJECTS_SCHEMA, "projects": [{"profile": shown, "name": "shop", "lastUsedAt": null}]})
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    // The same profile again, through its file: no second entry, the new name stays.
    let again = add(&file, &profile, Some("My\nshop")).unwrap();
    assert_eq!(
        (&again["added"], &again["name"]),
        (&json!(false), &json!("My shop"))
    );
    assert_eq!(Registry::load(&file).entries().len(), 1);
    let id = again["id"].as_str().unwrap();
    touch(&file, id, 77).unwrap();
    assert_eq!(Registry::load(&file).entries()[0].last_used_at, Some(77));
}

#[test]
fn n07_unknown_members_survive_and_removing_deletes_no_file() {
    let temp = Temp::new();
    let profile = shop(&temp);
    let gone = temp.0.join("none/p.json").display().to_string();
    let file = temp.write(
        "config/projects.json",
        &json!({"schema": PROJECTS_SCHEMA, "groups": ["x"], "projects": [
            {"profile": gone, "name": "Old", "lastUsedAt": 1, "color": "blue"}, {"future": true}]})
        .to_string(),
    );
    add(&file, &profile, None).unwrap();
    let after = saved(&file);
    assert_eq!(after["groups"], json!(["x"]));
    assert_eq!(after["projects"][0]["color"], "blue");
    assert_eq!(after["projects"][1], json!({"future": true}));
    let removed = remove(&file, "shop").unwrap();
    assert_eq!(
        (&removed["removed"]["name"], &removed["filesDeleted"]),
        (&json!("shop"), &json!(false))
    );
    assert!(profile.is_file() && temp.0.join("shop/features/login.feature").is_file());
    assert_eq!(saved(&file)["projects"].as_array().unwrap().len(), 2);
    // A project that is gone from the disk can still be forgotten, by its path too.
    assert_eq!(
        inspect(&Registry::load(&file).entries()[0])["missing"],
        true
    );
    remove(&file, &gone).unwrap();
    assert_eq!(remove(&file, "Old").unwrap_err().code, "PROJECT_NOT_FOUND");
}

#[test]
fn n07_a_list_it_cannot_read_is_explained_and_kept_aside() {
    let temp = Temp::new();
    let profile = shop(&temp);
    let file = temp.write("config/projects.json", "{\"schema\"");
    let shown = list(&Registry::load(&file));
    assert_eq!(
        (&shown["problem"]["code"], &shown["projects"]),
        (&json!("PROJECTS_FILE_INVALID"), &json!([]))
    );
    assert_eq!(
        remove(&file, "x").unwrap_err().code,
        "PROJECTS_FILE_INVALID"
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "{\"schema\"",
        "reading changes nothing"
    );
    let added = add(&file, &profile, None).unwrap();
    let aside = PathBuf::from(added["keptAside"].as_str().unwrap());
    assert_eq!(std::fs::read_to_string(&aside).unwrap(), "{\"schema\"");
    assert_eq!(Registry::load(&file).entries().len(), 1);
    // A second accident does not replace the first copy.
    std::fs::write(&file, "[]").unwrap();
    let again = add(&file, &profile, None).unwrap();
    assert_ne!(again["keptAside"], added["keptAside"]);
    assert_eq!(std::fs::read_to_string(&aside).unwrap(), "{\"schema\"");
    // A later version's list is never replaced.
    let newer = r#"{"schema":"nautaz.projects/v2","projects":{}}"#;
    std::fs::write(&file, newer).unwrap();
    assert_eq!(
        add(&file, &profile, None).unwrap_err().code,
        "PROJECTS_FILE_NEWER"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
}

#[test]
fn n07_only_a_project_profile_can_be_added() {
    let temp = Temp::new();
    let file = temp.0.join("config/projects.json");
    let package = temp.write("web/package.json", "{\"name\":\"web\"}");
    assert_eq!(
        add(&file, &package, None).unwrap_err().code,
        "PROJECT_INVALID"
    );
    let none = add(&file, &temp.0.join("web"), None).unwrap_err();
    assert_eq!(
        (none.code.as_str(), &none.details.unwrap()["create"]),
        ("PROJECT_NOT_FOUND", &json!(true))
    );
    assert_eq!(
        add(&file, &temp.0.join("nowhere"), None).unwrap_err().code,
        "PROJECT_NOT_FOUND"
    );
    assert!(!file.exists());
    // One with mistakes can: this is where they are shown.
    let broken = temp.write(
        "web/a.project.json",
        r#"{"schema":"nautaz.project/v1","name":"web","suites":[]}"#,
    );
    let added = add(&file, &temp.0.join("web"), None).unwrap();
    assert_eq!(added["valid"], false);
    assert_eq!(added["problems"][0]["location"], "suites");
    std::fs::copy(broken, temp.0.join("web/b.project.json")).unwrap();
    let several = add(&file, &temp.0.join("web"), None).unwrap_err();
    assert!(
        several.message.contains("a.project.json, b.project.json"),
        "{several}"
    );
}

#[test]
fn n07_a_project_says_what_it_has_needs_and_gets_wrong() {
    let temp = Temp::new();
    let profile = shop(&temp);
    let entry = Entry {
        id: "p".into(),
        profile,
        name: "Shop".into(),
        last_used_at: None,
    };
    let shown = inspect(&entry);
    assert_eq!(shown["valid"], true, "{shown}");
    assert_eq!(
        shown["suites"],
        json!([{"id": "login", "features": ["features/login.feature"], "scenarios": 1, "tags": []}])
    );
    assert_eq!(
        (
            &shown["cells"],
            &shown["viewports"][0]["id"],
            &shown["engine"]
        ),
        (&json!(2), &json!("mobile"), &json!("chromium"))
    );
    assert_eq!(
        shown["secrets"],
        json!({"needed": ["SHOP_PASS"], "missing": ["SHOP_PASS"]})
    );
    assert!(!shown["baseUrl"].as_str().unwrap().contains("abc"));
    temp.write(
        "shop/features/login.feature",
        &format!("{FEATURE}    And I do a dance\n"),
    );
    let shown = inspect(&entry);
    assert_eq!(shown["valid"], false);
    assert_eq!(shown["problems"][0]["location"], "features/login.feature:5");
    temp.write("shop/features/login.feature", "nothing");
    assert_eq!(
        inspect(&entry)["problems"][0]["location"],
        "features/login.feature"
    );
    std::fs::remove_file(temp.0.join("shop/features/login.feature")).unwrap();
    assert_eq!(
        inspect(&entry)["problems"][0]["location"],
        "suites[0].features[0]"
    );
}

#[test]
fn n07_a_first_profile_never_replaces_a_file() {
    let temp = Temp::new();
    let file = temp.0.join("config/projects.json");
    let folder = temp.0.join("Tienda Ñandú");
    std::fs::create_dir(&folder).unwrap();
    let made = init(&file, &folder, None, None).unwrap();
    assert_eq!(
        (&made["valid"], &made["added"]),
        (&json!(true), &json!(true)),
        "{made}"
    );
    assert_eq!(made["created"].as_array().unwrap().len(), 2);
    assert_eq!(made["name"], "Tienda Ñandú");
    let profile = folder.join(PROFILE_FILE);
    let before = std::fs::read(&profile).unwrap();
    assert_eq!(
        init(&file, &folder, None, None).unwrap_err().code,
        "PROJECT_EXISTS"
    );
    assert_eq!(std::fs::read(&profile).unwrap(), before);
    // Features that exist are used, not joined by an example.
    let own = temp.write("own/features/cart.feature", FEATURE);
    let made = init(
        &file,
        &temp.0.join("own"),
        Some("Cart"),
        Some("http://127.0.0.1:9"),
    )
    .unwrap();
    assert_eq!(made["created"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&made["name"], &made["baseUrl"]),
        (&json!("Cart"), &json!("http://127.0.0.1:9/"))
    );
    assert_eq!(std::fs::read_to_string(own).unwrap(), FEATURE);
    // A mistake leaves nothing behind.
    let empty = temp.0.join("empty");
    std::fs::create_dir(&empty).unwrap();
    assert_eq!(
        init(&file, &empty, None, Some("ftp://x")).unwrap_err().code,
        "PROJECT_INVALID"
    );
    assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn n08_a_run_says_what_is_missing_and_writes_nothing() {
    use std::io::{BufRead, BufReader};
    let temp = Temp::new();
    let entry = Entry {
        id: "p".into(),
        profile: shop(&temp),
        name: "Shop".into(),
        last_used_at: None,
    };
    let socket = temp.0.join("s");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let daemon = std::thread::spawn(move || {
        let mut methods = Vec::new();
        for result in [
            json!({"browserAvailable": false, "engine": "none"}),
            json!({"engine": "cef"}),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            methods.push(serde_json::from_str::<Value>(&line).unwrap()["method"].clone());
            writeln!(
                stream,
                "{}",
                json!({"id": "x", "ok": true, "result": result})
            )
            .unwrap();
        }
        methods
    });
    let refused = preflight(&entry, &socket).unwrap_err();
    assert_eq!(refused.code, "ENGINE_NOT_INSTALLED");
    assert!(refused.message.contains("Chromium"));
    let refused = preflight(&entry, &socket).unwrap_err();
    assert_eq!(refused.code, "PROJECT_SECRETS_MISSING");
    assert_eq!(refused.details.unwrap()["missing"], json!(["SHOP_PASS"]));
    assert_eq!(daemon.join().unwrap(), ["capabilities", "capabilities"]);
    // Mistakes are found without asking anyone.
    temp.write("shop/features/login.feature", "nothing");
    assert_eq!(
        preflight(&entry, &temp.0.join("none")).unwrap_err().code,
        "PROJECT_INVALID"
    );
    assert!(!temp.0.join("shop").join(DEFAULT_ARTIFACTS_DIR).exists());
}

#[test]
fn n12_the_command_line() {
    let args = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    let parsed = Parsed::new(&args(&["--name", "--odd", "/p"]), &["--name"], &[]).unwrap();
    assert_eq!(
        (parsed.target().unwrap(), parsed.option("--name")),
        ("/p", Some("--odd"))
    );
    for bad in [
        &["a", "b"][..],
        &["--name"],
        &["--what", "a"],
        &["--events=1", "a"],
    ] {
        assert_eq!(
            Parsed::new(&args(bad), &["--name"], &["--events"])
                .err()
                .unwrap()
                .code,
            "INVALID_ARGUMENT",
            "{bad:?}"
        );
    }
}
