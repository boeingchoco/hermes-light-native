use super::*;

const NAME: &str = "sample";

fn pin(name: &str) -> Pin {
    Pin { name: name.into(), repo: "org/project".into(), sha: "a".repeat(40), subdir: String::new() }
}

fn folders() -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let app = root.join("app");
    let home = root.join("home");
    fs::create_dir_all(&app).unwrap();
    fs::create_dir_all(home.join("desktop-plugins/sample")).unwrap();
    (app, home)
}

#[test]
fn foreign_code_is_inert_and_a_changed_body_needs_new_consent() {
    let (app, home) = folders();
    let path = home.join("desktop-plugins/sample/plugin.js");
    fs::write(&path, "throw Error('must not evaluate')").unwrap();
    let scan = || discover(&app, Some(&home)).remove(0);
    let item = scan();
    assert!(!item.on);
    assert!(!item.changed);
    assert!(item.source().is_err());
    item.choose(true).unwrap();
    assert!(scan().on);
    assert!(item.remove().is_err());
    let approved = scan();
    fs::write(&path, "different").unwrap();
    assert!(approved.source().is_err());
    assert!(!scan().on);
    assert!(scan().changed);
    scan().choose(false).unwrap();
    assert!(!scan().on);
    assert!(!scan().changed);
    assert_eq!(fs::read_to_string(path).unwrap(), "different");
}

#[test]
fn install_is_atomic_and_never_overwrites_a_folder_or_inherits_a_choice() {
    for enabled in [false, true] {
        let (app, home) = folders();
        let code = "export default {}";
        fs::write(home.join("desktop-plugins/sample/plugin.js"), code).unwrap();
        let pin = pin(NAME);
        install(&app, &pin, NAME, code, enabled).unwrap();
        assert!(install(&app, &pin, NAME, "other", true).is_err());
        let rows = discover(&app, Some(&home));
        assert_eq!(rows.len(), 2);
        assert!(rows[0].owned);
        assert_eq!(rows[0].on, enabled);
        assert!(!rows[1].on);
        rows[0].choose(false).unwrap();
        assert!(!discover(&app, None)[0].on);
        rows[0].remove().unwrap();
        assert!(discover(&app, None).is_empty());
        assert_eq!(discover(&app, Some(&home)).len(), 1);
    }
}

#[test]
fn storage_is_separate_and_an_oversize_write_keeps_the_old_value() {
    let (app, home) = folders();
    fs::write(home.join("desktop-plugins/sample/plugin.js"), "fixture").unwrap();
    let row = discover(&app, Some(&home)).remove(0);
    let store = row.store("a", "profile");
    store.set(&serde_json::json!({"hello":true})).unwrap();
    assert!(store.set(&serde_json::json!({"a":"x".repeat(128*1024)})).is_err());
    assert_eq!(store.get()["hello"], true);
    assert_ne!(row.store("b", "profile").get()["hello"], true);
    assert_ne!(row.store("a", "other").get()["hello"], true);
}

#[cfg(unix)]
#[test]
fn linked_folders_are_never_write_targets() {
    let (app, home) = folders();
    std::os::unix::fs::symlink(home.join("desktop-plugins"), app.join("desktop-plugins")).unwrap();
    assert!(install(&app, &pin(NAME), "new", "test", true).is_err());
    assert!(!home.join("desktop-plugins/new").exists());
}

#[test]
fn a_reinstall_gets_the_new_decision_but_keeps_plugin_data() {
    let (app, _) = folders();
    let pin = pin(NAME);
    let current = || discover(&app, None).remove(0);
    for (code, on) in [("first", true), ("first", true), ("second", false), ("third", true)] {
        install(&app, &pin, NAME, code, on).unwrap();
        let item = current();
        assert_eq!(item.on, on);
        assert!(!item.changed);
        let data = item.store("server", "profile");
        if !data.get().as_object().unwrap().is_empty() {
            assert_eq!(data.get()["n"], 3);
        }
        data.set(&json!({"n":3})).unwrap();
        let path = item.folder.join("plugin.js");
        fs::write(&path, "other").unwrap();
        assert!(!current().on);
        assert!(current().changed);
        fs::write(&path, code).unwrap();
        item.remove().unwrap();
    }
    // The origin file alone does not prove consent on another computer.
    let (other, _) = folders();
    install(&app, &pin, NAME, "copy", true).unwrap();
    let target = other.join("desktop-plugins/sample");
    fs::create_dir_all(&target).unwrap();
    for name in ["plugin.js", "origin.json"] {
        fs::copy(current().folder.join(name), target.join(name)).unwrap();
    }
    assert!(!discover(&other, None)[0].on);
    assert_eq!(current().store("server", "profile").get()["n"], 3);
}

#[test]
fn another_project_with_the_name_of_a_removed_one_starts_without_its_values() {
    let (app, home) = folders();
    let from = |repo: &str, subdir: &str| Pin { repo: repo.into(), subdir: subdir.into(), ..pin("entry") };
    let values = |pin: &Pin| {
        install(&app, pin, NAME, "code", true).unwrap();
        let item = discover(&app, None).remove(0);
        item.remove().unwrap();
        item.store("server", "profile")
    };
    let first = from("https://github.com/org/project", "desktop");
    values(&first).set(&json!({"token": "SECRET"})).unwrap();
    for same in [
        Pin { sha: "b".repeat(40), name: "renamed".into(), ..first.clone() },
        from("https://github.com/Org/Project.git", "desktop"),
        from("org/project", "desktop"),
    ] {
        assert_eq!(values(&same).get()["token"], "SECRET", "{same:?}");
    }
    for other in
        [from("https://github.com/evil/project", "desktop"), from("org/project", ""), from("org/project", "Desktop")]
    {
        assert_eq!(values(&other).get(), json!({}), "{other:?}");
    }

    // What the app stored before it told origins apart belongs to nobody it can name.
    let old = json!([source_key(true, &app.join("desktop-plugins"), NAME), "server", "profile"]).to_string();
    Store::new(&app, &hash(old.as_bytes())).set(&json!({"token": "OLD"})).unwrap();
    assert_eq!(values(&from("https://github.com/evil/project", "")).get(), json!({}));
    // A folder of the user has no origin and keeps its place.
    fs::write(home.join("desktop-plugins/sample/plugin.js"), "own").unwrap();
    let own = json!([source_key(false, &home.join("desktop-plugins"), NAME), "server", "profile"]).to_string();
    Store::new(&app, &hash(own.as_bytes())).set(&json!({"n": 1})).unwrap();
    assert_eq!(discover(&app, Some(&home)).remove(0).store("server", "profile").get()["n"], 1);
}

#[test]
fn folder_names_are_safe_on_windows_too() {
    for name in ["radio", "a", "Mixed-Case_1.2", "console", "com", "com10", "nul-device", &"a".repeat(96)] {
        assert!(safe_name(name), "{name}");
    }
    for name in [
        "",
        ".",
        "..",
        ".hidden",
        "-x",
        "a.",
        "a..",
        "a ",
        "a b",
        "a/b",
        "a\\b",
        "c:",
        "a:stream",
        "a*",
        "é",
        "CON",
        "con",
        "Nul",
        "nul.txt",
        "aux.js",
        "PRN.tar.gz",
        "com1",
        "Lpt9.old",
        &"a".repeat(97),
    ] {
        assert!(!safe_name(name), "{name}");
    }
}

#[test]
fn a_file_is_installed_under_the_id_it_starts_with() {
    let (app, home) = folders();
    let entry = pin("hermes-token-speed");
    assert_eq!(name_for(&entry, Some("token-speed")).as_deref(), Some("token-speed"));
    assert_eq!(name_for(&entry, None).as_deref(), Some("hermes-token-speed"), "the file computes its id");
    for id in ["", "../up", "nul", "a.", "kanban", "Radio"] {
        assert!(name_for(&entry, Some(id)).is_none(), "{id}");
    }
    assert!(name_for(&pin("kanban"), None).is_none());

    assert!(!is_taken(&app, Some(&home), "token-speed"));
    install(&app, &entry, "token-speed", "code", true).unwrap();
    let item = discover(&app, None).remove(0);
    assert!(item.on, "the consent belongs to the folder");
    assert_eq!(item.name, "token-speed");
    assert!(item.is_called("hermes-token-speed") && item.is_called("token-speed") && !item.is_called("token"));
    for name in ["token-speed", "Token-Speed", "SAMPLE"] {
        assert!(is_taken(&app, Some(&home), name), "{name}");
    }
    assert!(!is_taken(&app, None, "sample"));
}
