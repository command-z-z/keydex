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
    assert!(check(
        "[recursive_grid]\nlevels=[['qw','as'],['abc','def']]\n[grid]\nsubgrid=false"
    ));
    for invalid in [
        "[]",
        "[[]]",
        "[['a']]",
        "[['qw','a']]",
        "[['qQ','as']]",
        "[['ab','中d']]",
    ] {
        assert!(!check(&format!("[recursive_grid]\nlevels={invalid}")));
    }
    assert!(check("[hints]\nalternate_hands=true\nalphabet='asdfjk'"));
    assert!(!check("[hints]\nalternate_hands=true\nalphabet='qwer'"));
    assert!(!check("[hints]\nrefersh_ms=700"));
    assert!(!check("[theme]\nbackground='999'"));
    assert!(!check("[apps.foo.hints]\nrefresh_ms=1"));
    assert!(!check("[modes.foo]\na='unknown'"));
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn init_works_without_a_desktop_and_preserves_existing_config_and_symlinks() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = std::env::temp_dir().join(format!("keydex-init-{}", std::process::id()));
    std::fs::create_dir(&temp).unwrap();
    let dest = temp.join("keydex/config.toml");
    let init = || {
        Command::new(env!("CARGO_BIN_EXE_keydex"))
            .args(["config", "init"])
            .env_clear()
            .env("XDG_CONFIG_HOME", &temp)
            .output()
            .unwrap()
    };
    let result = init();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        std::fs::read(&dest).unwrap(),
        include_bytes!("../examples/keydex.toml")
    );
    assert_eq!(
        std::fs::metadata(&dest).unwrap().permissions().mode() & 0o077,
        0
    );
    std::fs::write(&dest, "[hints]\nrepeat=true\n").unwrap();
    assert!(!init().status.success());
    assert_eq!(
        std::fs::read_to_string(&dest).unwrap(),
        "[hints]\nrepeat=true\n"
    );
    std::fs::remove_file(&dest).unwrap();
    let other = temp.join("unrelated");
    symlink(&other, &dest).unwrap();
    assert!(!init().status.success());
    assert!(!other.exists());
    std::fs::remove_dir_all(temp).unwrap();
}

#[test]
fn doctor_reports_version_and_config_before_connecting_to_wayland() {
    let dir = std::env::temp_dir().join(format!("keydex-doctor-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("keydex")).unwrap();
    let config = dir.join("keydex/config.toml");
    let doctor = || {
        Command::new(env!("CARGO_BIN_EXE_keydex"))
            .arg("doctor")
            .env_clear()
            .env("XDG_CONFIG_HOME", &dir)
            .env("PATH", &dir)
            .output()
            .unwrap()
    };
    let first = String::from_utf8(doctor().stdout).unwrap();
    std::fs::write(&config, "[mistake]").unwrap();
    let failed = doctor();
    std::fs::write(&config, "[grid]\nsubgrid = false").unwrap();
    let valid = String::from_utf8(doctor().stdout).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        first.contains(env!("CARGO_PKG_VERSION")) && first.contains("keydex config init"),
        "{first}"
    );
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("invalid config"));
    assert!(
        valid.contains(&format!("Config: OK {}", config.display())),
        "{valid}"
    );
}
