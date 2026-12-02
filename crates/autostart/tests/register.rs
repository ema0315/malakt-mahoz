#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::path::{Path, PathBuf};

use malakt_autostart::{disable, enable, registered, supported, App};

fn entry_file(home: &Path, id: &str) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/LaunchAgents")
            .join(format!("{id}.plist"))
    } else {
        home.join("config/autostart").join(format!("{id}.desktop"))
    }
}

#[test]
fn enabling_registers_the_app_and_disabling_takes_it_out() {
    let home = tempfile::tempdir().unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var("XDG_CONFIG_HOME", home.path().join("config"));
    assert!(supported());

    let args = ["--profile".to_owned(), "q7xk2mvp".to_owned()];
    let app = App {
        id: "r4tn8wqz",
        name: "h2mv9cxe",
        args: &args,
    };
    let exe = home.path().join("z3pk/b8wd");
    assert_eq!(registered(app).unwrap(), None);

    enable(app, &exe).unwrap();
    let file = entry_file(home.path(), "r4tn8wqz");
    assert!(file.is_file());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("q7xk2mvp"), "{text}");
    assert_eq!(registered(app).unwrap(), Some(exe.clone()));

    let other = App {
        id: "y6qe5nra",
        name: "k9sv",
        args: &[],
    };
    assert_eq!(registered(other).unwrap(), None);

    enable(app, &exe).unwrap();
    assert_eq!(registered(app).unwrap(), Some(exe));

    disable(app).unwrap();
    assert!(!file.exists());
    assert_eq!(registered(app).unwrap(), None);
}
