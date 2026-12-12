use super::*;

const ORACLE: &str = include_str!("../../tests/fixtures/neru.txt");
const KEYS: &str = "asdfghjkl";

#[test]
fn replay_neru_hint_labels() {
    for line in ORACLE.lines().filter(|l| l.starts_with("hint ")) {
        let parts: Vec<_> = line.split_whitespace().collect();
        let got = labels(parts[2], parts[3].parse().unwrap(), parts[1] == "reverse").unwrap();
        assert_eq!(got.join(","), parts[4], "{line}");
    }
}

#[test]
fn replay_neru_bisection_and_history() {
    for line in ORACLE.lines().filter(|l| l.starts_with("bisect ")) {
        let parts: Vec<_> = line.split_whitespace().collect();
        let mut s = Session::new(Mode::Bisect, 1919, 1079, vec![], KEYS, false).unwrap();
        for k in parts[1].chars() {
            let key = match k {
                '-' => Key::Backspace,
                '!' => Key::Space,
                c => Key::Letter(c),
            };
            assert_eq!(s.on_key(key), Outcome::Continue);
        }
        assert_eq!(
            s.on_key(Key::Enter),
            Outcome::Select(Point {
                x: parts[2].parse().unwrap(),
                y: parts[3].parse().unwrap()
            }),
            "{line}"
        );
    }
}

#[test]
fn key_prefixes_do_not_conflict() {
    for n in 1..=512 {
        let mut codes = labels(KEYS, n, false).unwrap();
        assert_eq!(codes.len(), n);
        codes.sort();
        assert!(codes.windows(2).all(|c| !c[1].starts_with(&c[0])));
    }
    assert!(labels("aaA", 1, false).is_err());
    assert!(labels("ab", 9, false).is_err());
    assert!(labels("a+", 2, false).is_err());
}

#[test]
fn hints_sort_crop_and_drop_duplicate_centers() {
    let targets = vec![
        Rect {
            x: -5,
            y: 21,
            w: 15,
            h: 8,
        },
        Rect {
            x: 42,
            y: 3,
            w: 10,
            h: 16,
        },
        Rect {
            x: 3,
            y: 3,
            w: 8,
            h: 4,
        },
        Rect {
            x: 2,
            y: 2,
            w: 10,
            h: 6,
        },
        Rect {
            x: 100,
            y: 0,
            w: 20,
            h: 3,
        },
        Rect {
            x: 1,
            y: 2,
            w: 0,
            h: 0,
        },
    ];
    let mut s = Session::new(Mode::Hints, 100, 50, targets, KEYS, false).unwrap();
    assert_eq!(s.view().badges.len(), 3);
    assert_eq!(
        s.on_key(Key::Letter('S')),
        Outcome::Select(Point { x: 47, y: 11 })
    );
    assert_eq!(
        s.on_key(Key::Letter('d')),
        Outcome::Select(Point { x: 5, y: 25 })
    );
}

#[test]
fn prefixes_narrow_without_relabeling_and_backspace_undoes() {
    let rects = (0..10)
        .map(|i| Rect {
            x: i * 15,
            y: 0,
            w: 10,
            h: 10,
        })
        .collect();
    let mut s = Session::new(Mode::Hints, 200, 50, rects, KEYS, false).unwrap();
    assert_eq!(s.on_key(Key::Letter('l')), Outcome::Continue);
    assert_eq!(s.view().badges.len(), 2);
    assert_eq!(s.view().badges[1].label, "LS");
    assert_eq!(s.view().badges[1].typed, 1);
    assert_eq!(s.on_key(Key::Letter('z')), Outcome::Continue);
    assert_eq!(s.on_key(Key::Backspace), Outcome::Continue);
    assert_eq!(s.view().badges.len(), 10);
    assert_eq!(s.on_key(Key::Escape), Outcome::Cancel);
}

#[test]
fn grid_refines_and_can_restore_or_confirm_a_cell() {
    let mut s = Session::new(Mode::Grid, 900, 450, vec![], KEYS, false).unwrap();
    assert_eq!(s.view().badges.len(), 81);
    s.on_key(Key::Letter('l'));
    s.on_key(Key::Letter('a'));
    assert_eq!(s.view().badges.len(), 9);
    assert_eq!(
        s.on_key(Key::Enter),
        Outcome::Select(Point { x: 50, y: 425 })
    );
    assert_eq!(
        s.on_key(Key::Letter('l')),
        Outcome::Select(Point { x: 83, y: 441 })
    );
    s.on_key(Key::Backspace);
    assert_eq!(s.view().badges.len(), 9);
    s.on_key(Key::Backspace);
    assert_eq!(s.view().badges.len(), 81);
}

#[test]
fn tab_is_an_escape_hatch_for_missing_targets() {
    let mut s = Session::new(
        Mode::Hints,
        900,
        450,
        vec![Rect {
            x: 40,
            y: 40,
            w: 12,
            h: 12,
        }],
        KEYS,
        false,
    )
    .unwrap();
    s.on_key(Key::Tab);
    assert_eq!(s.view().badges.len(), 81);
    s.on_key(Key::Tab);
    s.resize(800, 400);
    assert_eq!(
        s.on_key(Key::Enter),
        Outcome::Select(Point { x: 400, y: 200 })
    );
    s.on_key(Key::Tab);
    assert_eq!(s.view().badges.len(), 9);
    s.on_key(Key::Tab);
    assert_eq!(s.view().badges.len(), 1);
}

#[test]
fn recursive_grid_refines_until_enter_and_space_starts_over() {
    let mut s = Session::new(Mode::RecursiveGrid, 900, 450, vec![], KEYS, false).unwrap();
    assert_eq!(s.view().badges[4].label, "G");
    for c in ['r', 'n'] {
        assert_eq!(s.on_key(Key::Letter(c)), Outcome::Continue);
    }
    assert_eq!(
        s.on_key(Key::Enter),
        Outcome::Select(Point { x: 250, y: 125 })
    );
    s.on_key(Key::Space);
    assert_eq!(
        s.on_key(Key::Enter),
        Outcome::Select(Point { x: 450, y: 225 })
    );
}

#[test]
fn hint_search_keeps_labels_and_tabs_through_matches() {
    let targets = ["设置", "Help", "深圳"]
        .into_iter()
        .enumerate()
        .map(|(i, t)| Target {
            rect: Rect {
                x: i as i32 * 100,
                y: 10,
                w: 40,
                h: 20,
            },
            text: t.into(),
            role: String::new(),
        })
        .collect::<Vec<_>>();
    let mut session = Session::new(
        Mode::Hints,
        500,
        300,
        targets.iter().map(|t| t.rect).collect(),
        KEYS,
        false,
    )
    .unwrap();
    session.describe(targets);
    for key in [Key::Symbol('/'), Key::Letter('s'), Key::Letter('z')] {
        assert_eq!(session.on_key(key), Outcome::Continue);
    }
    assert_eq!(
        session
            .view()
            .badges
            .iter()
            .map(|b| b.label.as_str())
            .collect::<Vec<_>>(),
        ["A", "D"]
    );
    session.on_key(Key::Tab);
    assert_eq!(
        session.on_key(Key::Enter),
        Outcome::Select(Point { x: 220, y: 20 })
    );
    session.on_key(Key::Letter('q'));
    assert_eq!(session.on_key(Key::Enter), Outcome::Continue);
    assert_eq!(session.on_key(Key::Escape), Outcome::Continue);
    assert_eq!(session.view().badges.len(), 3);
}
