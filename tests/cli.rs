use std::process::Command;

#[test]
fn help_exposes_navigation_commands() {
    let out = Command::new(env!("CARGO_BIN_EXE_keydex"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success());
    let help = String::from_utf8(out.stdout).unwrap();
    for value in [
        "hints",
        "grid",
        "bisect",
        "recursive_grid",
        "vim",
        "monitor",
        "scroll",
        "mode",
        "--config",
        "doctor",
        "--dry-run",
        "--targets",
    ] {
        assert!(help.contains(value), "missing {value}");
    }
}

#[test]
fn invalid_combinations_fail_before_touching_the_desktop() {
    for args in [
        &["hints", "--targets", "-", "--strategy", "contour"][..],
        &["grid", "--targets", "-"],
        &["mode"],
        &["scroll", "--dump"],
        &["grid", "foo"],
        &["vim", "--strategy", "contour"],
        &["hints", "--config", "app.toml"],
        &["monitor", "--action", "left_click"],
        &["hints", "--action", "run"],
        &["hints", "--alphabet", "Aaa"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_keydex"))
            .args(args)
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap();
        assert!(!out.status.success(), "{args:?}");
        assert!(!String::from_utf8_lossy(&out.stderr).contains("hyprctl"));
    }
}

#[test]
fn configuration_check_is_offline_and_rejects_unknown_settings() {
    let dir = std::env::temp_dir().join(format!("keydex-check-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("config.toml");
    let check = |text: &str| {
        std::fs::write(&file, text).unwrap();
        Command::new(env!("CARGO_BIN_EXE_keydex"))
            .args(["config", "check", "--config"])
            .arg(&file)
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(check(
        "[hints]\nstrategy='vision'\n[apps.kitty.hints]\nalphabet='asd'\n[theme]\nbackground='#123abc'"
    ));
    assert!(!check("[hints]\nrefersh_ms=700"));
    assert!(!check("[theme]\nbackground='999'"));
    assert!(!check("[apps.foo.hints]\nrefresh_ms=1"));
    assert!(!check("[modes.foo]\na='unknown'"));
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
