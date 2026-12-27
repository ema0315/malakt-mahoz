#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;

#[test]
fn the_names_on_the_path_are_the_terminal_and_launchers_keep_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let unpacked = dir.path().join("unpacked");
    let packaging = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging");
    std::fs::create_dir_all(&unpacked).unwrap();
    let autostart = home.join(".config/autostart");
    std::fs::create_dir_all(&autostart).unwrap();
    let old = home.join(".local/bin/malakt-mahoz");
    let entry = autostart.join("q7xk2mvp.desktop");
    std::fs::write(&entry, format!("Exec={}\n", old.display())).unwrap();
    for name in ["install.sh", "malakt-mahoz.desktop"] {
        std::fs::copy(packaging.join(name), unpacked.join(name)).unwrap();
    }
    std::fs::write(unpacked.join("malakt-mahoz"), "w4n9").unwrap();
    std::fs::write(unpacked.join("malakt"), "z3k8").unwrap();
    std::fs::write(unpacked.join("io.github.ema0315.malakt-mahoz.png"), "").unwrap();
    let done = Command::new("bash")
        .arg(unpacked.join("install.sh"))
        .env("HOME", &home)
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .status()
        .unwrap();
    assert!(done.success());
    for name in ["malakt", "malakt-mahoz"] {
        let on_path = home.join(".local/bin").join(name);
        assert_eq!(std::fs::read_to_string(on_path).unwrap(), "z3k8");
    }
    let app = home.join(".local/lib/malakt-mahoz/malakt-mahoz");
    assert_eq!(std::fs::read_to_string(&app).unwrap(), "w4n9");
    let starts = format!("Exec={}\n", app.display());
    let menu = home.join(".local/share/applications/io.github.ema0315.malakt-mahoz.desktop");
    assert!(std::fs::read_to_string(menu).unwrap().contains(&starts));
    assert_eq!(std::fs::read_to_string(entry).unwrap(), starts);
}
