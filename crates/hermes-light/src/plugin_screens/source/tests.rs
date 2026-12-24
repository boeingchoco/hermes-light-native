use super::*;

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
        let pin = Pin { name: "sample".into(), repo: "org/project".into(), sha: "a".repeat(40), subdir: String::new() };
        install(&app, &pin, code, enabled).unwrap();
        assert!(install(&app, &pin, "other", true).is_err());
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
    let pin = Pin { name: "new".into(), repo: "org/project".into(), sha: "a".repeat(40), subdir: String::new() };
    assert!(install(&app, &pin, "test", true).is_err());
    assert!(!home.join("desktop-plugins/new").exists());
}

#[test]
fn a_reinstall_gets_the_new_decision_but_keeps_plugin_data() {
    let (app, _) = folders();
    let pin = Pin { name: "sample".into(), repo: "org/project".into(), sha: "a".repeat(40), subdir: String::new() };
    let current = || discover(&app, None).remove(0);
    for (code, on) in [("first", true), ("first", true), ("second", false), ("third", true)] {
        install(&app, &pin, code, on).unwrap();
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
    install(&app, &pin, "copy", true).unwrap();
    let target = other.join("desktop-plugins/sample");
    fs::create_dir_all(&target).unwrap();
    for name in ["plugin.js", "origin.json"] {
        fs::copy(current().folder.join(name), target.join(name)).unwrap();
    }
    assert!(!discover(&other, None)[0].on);
    assert_eq!(current().store("server", "profile").get()["n"], 3);
}
