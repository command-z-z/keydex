use super::*;

fn parse(raw: &[&str]) -> Result<Request> {
    Request::parse(&raw.iter().copied().map(String::from).collect::<Vec<_>>())
}

#[test]
fn only_interactive_commands_are_reachable_via_ipc() {
    for arg in [
        "daemon",
        "status",
        "macro",
        "config",
        "toggle",
        "/bin/true",
        "-h",
    ] {
        assert!(parse(&["run", arg]).is_err());
    }
    assert!(parse(&["run", "grid", "--dry-run"]).is_ok());
    assert!(parse(&["run", "vim", "--targets", "-"]).is_err());
    assert!(parse(&["run", "hints", "--bad-option"]).is_err());
    assert!(parse(&["run", "scroll", "--action", "left_click"]).is_err());
    assert!(parse(&["status", "extra"]).is_err());
    assert!(parse(&["query", "scroll"]).is_err());
    assert!(
        matches!(parse(&["query","monitors"]).unwrap(), Request::Query(args) if args == ["monitor", "--dump"])
    );
}

#[test]
fn macros_are_finite_and_validated_before_running_any_step() {
    validate_macros("[modes.demo]\na = 'left_click'").unwrap();
    let ok =
        "[modes.read]\nh = 'scroll_left'\n[macros]\na = [['grid'], ['scroll'], ['mode', 'read']]";
    validate_macros(ok).unwrap();
    for value in [
        "[]",
        "[['run']]",
        "[['macro', 'a']]",
        "[['grid'], ['daemon']]",
        "[['grid','--repeat']]",
        "[['grid','-r']]",
        "[['grid'],['scroll','--dump']]",
        "[['grid','--bogus']]",
        "[['mode']]",
        "[['grid'],['mode','missing']]",
        "[['grid','--action','unknown']]",
    ] {
        assert!(
            validate_macros(&format!("[macros]\na = {value}")).is_err(),
            "{value}"
        );
    }
    let long = "[macros]\na = [".to_owned() + &"['grid'],".repeat(33) + "]";
    assert!(validate_macros(&long).is_err());
}

#[test]
fn previews_keep_dumps_and_do_not_duplicate_dry_run() {
    let mut steps =
        parse_macros("[macros]\na = [['grid'], ['bisect','--dry-run'], ['monitor','--dump']]")
            .unwrap()
            .remove("a")
            .unwrap();
    preview(&mut steps);
    assert_eq!(steps[0], ["grid", "--dry-run"]);
    assert_eq!(steps[1], ["bisect", "--dry-run"]);
    assert_eq!(steps[2], ["monitor", "--dump"]);
}
