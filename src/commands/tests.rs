use super::*;
use Key::{Arrow, Digit, Escape, Letter};
use Outcome::{Cancel, Click, Continue, Launch, Scroll};

#[test]
fn wheel_and_long_jumps_stay_in_scroll_mode() {
    let mut keys = Commands::scroll();
    for (key, dx, dy) in [
        ('h', -1, 0),
        ('j', 0, 1),
        ('k', 0, -1),
        ('l', 1, 0),
        ('d', 0, 6),
        ('u', 0, -6),
    ] {
        assert_eq!(keys.handle(Letter(key), false), Scroll { dx, dy });
    }
    assert_eq!(keys.handle(Arrow('k'), false), Scroll { dx: 0, dy: -1 });
    assert_eq!(keys.handle(Letter('g'), false), Continue);
    assert_eq!(keys.handle(Letter('g'), false), Scroll { dx: 0, dy: -100 });
    assert_eq!(keys.handle(Letter('g'), true), Scroll { dx: 0, dy: 100 });
    assert_eq!(keys.handle(Escape, false), Cancel);
}

#[test]
fn scroll_prefix_is_bounded_and_cleared_after_a_command() {
    let mut keys = Commands::scroll();
    let idle = keys.status();
    for _ in 0..100 {
        assert_eq!(keys.handle(Digit(9), false), Continue);
    }
    assert!(keys.status().contains("99"));
    assert_eq!(keys.handle(Letter('j'), false), Scroll { dx: 0, dy: 99 });
    assert_eq!(keys.status(), idle);
    assert_eq!(keys.handle(Letter('j'), false), Scroll { dx: 0, dy: 1 });
    assert_eq!(keys.handle(Letter('g'), false), Continue);
    assert_eq!(keys.handle(Letter('x'), false), Continue);
    assert_eq!(keys.handle(Letter('g'), false), Continue);
}

#[test]
fn named_modes_are_case_sensitive_and_do_not_split_or_expand_argv() {
    let mut keys = Commands::parse(
        "read",
        r#"
[modes.other]
j = "scroll_up"
[modes.read]
j = "page_down"
J = "double_click"
2 = ["app", "an argument", "$HOME", "&&", "a;b"]
"#,
    )
    .unwrap();
    assert!(keys.status().contains("read"));
    assert_eq!(keys.handle(Letter('j'), false), Scroll { dx: 0, dy: 6 });
    assert_eq!(keys.handle(Letter('j'), true), Click(Action::DoubleClick));
    assert_eq!(
        keys.handle(Digit(2), false),
        Launch(
            ["app", "an argument", "$HOME", "&&", "a;b"]
                .map(String::from)
                .to_vec()
        )
    );
    assert_eq!(keys.handle(Letter('k'), false), Continue);
    assert_eq!(keys.handle(Escape, false), Cancel);
}

#[test]
fn bad_mode_definitions_fail_before_a_key_can_be_pressed() {
    for invalid in [
        "",
        "x = 'typo'",
        "x = []",
        "x = ['']",
        "x = [1]",
        "x = 'move_mouse'",
        "Esc = 'scroll_up'",
        "a = 'top'\na = 'bottom'",
        r#"x = ["app", "\u0000"]"#,
    ] {
        let text = format!("[modes.test]\n{invalid}");
        assert!(Commands::parse("test", &text).is_err(), "{invalid}");
    }
    assert!(Commands::parse("missing", "[modes.example]\nk = 'scroll_up'").is_err());
}

#[test]
fn example_loads_from_a_private_file_but_not_a_shared_writable_one() {
    use std::{
        fs::{self, Permissions},
        io::Write,
        os::unix::fs::{OpenOptionsExt, PermissionsExt},
    };
    let path = std::env::temp_dir().join(format!("keydex-bindings-{}.toml", std::process::id()));
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    file.write_all(include_bytes!("../../examples/keydex.toml"))
        .unwrap();
    let private = Commands::custom("read", &path);
    file.set_permissions(Permissions::from_mode(0o620)).unwrap();
    let shared = Commands::custom("read", &path);
    fs::remove_file(path).unwrap();
    let mut keys = private.unwrap();
    assert_eq!(keys.handle(Letter('j'), false), Scroll { dx: 0, dy: 1 });
    assert!(shared.is_err());
}

#[test]
fn enter_completes_a_scroll_step_without_cancelling_the_macro() {
    let mut commands = Commands::scroll();
    assert!(matches!(
        commands.handle(Key::Letter('j'), false),
        Outcome::Scroll { .. }
    ));
    assert!(commands.status().contains("Enter"));
    assert_eq!(commands.handle(Key::Enter, false), Outcome::Finish);
    assert_eq!(commands.handle(Key::Escape, false), Outcome::Cancel);
}
