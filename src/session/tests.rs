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

fn target(index: i32, text: &str) -> Target {
    Target {
        rect: Rect {
            x: index % 32 * 20,
            y: index / 32 * 20,
            w: 14,
            h: 12,
        },
        text: text.into(),
        role: format!("role{index}"),
    }
}

fn hints_session(targets: Vec<Target>, keys: &str, reverse: bool) -> Session {
    let mut session = Session::new(
        Mode::Hints,
        800,
        600,
        targets.iter().map(|t| t.rect).collect(),
        keys,
        reverse,
    )
    .unwrap();
    session.describe(targets);
    session
}

#[test]
fn search_ranks_all_targets_before_capping_the_view() {
    for (keys, reverse, limit) in [(KEYS, false, 512), ("ab", true, 8)] {
        let mut targets = (0..limit)
            .map(|i| target(i, "Setting options"))
            .collect::<Vec<_>>();
        targets.push(target(limit, "Setting"));
        targets.push(target(limit + 1, "设置"));
        let mut session = hints_session(targets, keys, reverse);
        let original = session.view().badges;
        assert_eq!(original.len(), limit as usize);
        session.start_search("setting".into());
        let result = session.view();
        assert_eq!(result.badges.len(), original.len());
        assert_eq!(result.cursor, Some(target(limit, "").rect));
        assert_eq!(session.description(&result.badges[0].label).0, "Setting");
        assert_eq!(result.badges[1..], original[..original.len() - 1]);
        let labels = result
            .badges
            .iter()
            .map(|b| &b.label)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(labels.len(), original.len());
        session.start_search("sz".into());
        let picked = session.view().badges;
        assert_eq!(picked.len(), 1);
        assert_eq!(session.description(&picked[0].label).0, "设置");
        assert_eq!(
            session.on_key(Key::Enter),
            Outcome::Select(target(limit + 1, "").rect.center())
        );
        session.on_key(Key::Escape);
        assert_eq!(session.view().badges, original);
        assert_eq!(session.description(&original[0].label).0, "Setting options");
    }
}

#[test]
fn same_point_aliases_choose_matching_name_and_restore_default() {
    let blank = target(0, "");
    let named = target(0, "设置");
    let mut near = target(1, "Settings");
    near.rect.x = 2;
    let mut session = hints_session(vec![blank, named, near], KEYS, false);
    assert_eq!(session.view().badges.len(), 1);
    assert_eq!(session.description("A"), ("设置", "role0"));
    session.start_search("settings".into());
    assert_eq!(session.description("A"), ("Settings", "role1"));
    assert_eq!(session.view().badges.len(), 1);
    session.on_key(Key::Escape);
    assert_eq!(session.description("A"), ("设置", "role0"));
}

#[test]
fn ranked_search_prefers_exact_then_prefix_word_initial_and_substring() {
    let mut session = hints_session(
        ["Reszta", "设置", "Open sz tab", "SZOO", "SZ", "sz", "深圳"]
            .into_iter()
            .enumerate()
            .map(|(i, text)| target(i as i32, text))
            .collect(),
        KEYS,
        false,
    );
    session.start_search("sz".into());
    let result = session.view();
    let labels = result
        .badges
        .iter()
        .map(|b| b.label.as_str())
        .collect::<Vec<_>>();
    assert_eq!(labels, ["G", "H", "F", "D", "S", "J", "A"]);
    session.on_key(Key::Tab);
    assert_eq!(
        session.on_key(Key::Enter),
        Outcome::Select(target(5, "").rect.center())
    );
    session.on_key(Key::Arrow('h'));
    assert_eq!(
        session.on_key(Key::Enter),
        Outcome::Select(target(4, "").rect.center())
    );
    session.on_key(Key::Letter('o'));
    assert_eq!(
        session.on_key(Key::Enter),
        Outcome::Select(target(3, "").rect.center())
    );
}

#[test]
fn configurable_grid_keys_set_dimensions_and_distinct_subgrids() {
    let mut s = Session::new(Mode::Grid, 900, 450, vec![], KEYS, false).unwrap();
    s.grid_keys = GridKeys {
        row_keys: "Qw".into(),
        column_keys: "ert".into(),
        subgrid_keys: "qweasdzxc".into(),
        recursive_keys: "zxcvbnmas".into(),
        ..GridKeys::default()
    };
    s.grid_keys.check().unwrap();
    let view = s.view();
    assert_eq!(view.badges.len(), 6);
    assert_eq!(view.badges[5].label, "WT");
    s.on_key(Key::Letter('w'));
    assert_eq!(s.view().badges.len(), 3);
    s.on_key(Key::Letter('t'));
    assert_eq!(s.view().badges.len(), 9);
    assert_eq!(s.view().badges[0].label, "Q");
    assert!(s.view().status.contains("Q W E / A S D / Z X C"));
    assert_eq!(
        s.on_key(Key::Letter('q')),
        Outcome::Select(Point { x: 650, y: 262 })
    );
    s.on_key(Key::Tab);
    s.on_key(Key::Tab);
    assert_eq!(s.view().badges[0].label, "Z");
    assert!(s.view().status.contains("Z X C / V B N / M A S"));
    s.on_key(Key::Letter('z'));
    assert_eq!(
        s.on_key(Key::Enter),
        Outcome::Select(Point { x: 150, y: 75 })
    );
}

#[test]
fn grids_reject_duplicate_letters_and_invalid_layouts() {
    for keys in ["q", "qq", "qAaz", "q1", "q文"] {
        let grid = GridKeys {
            column_keys: keys.into(),
            ..GridKeys::default()
        };
        assert!(grid.check().is_err(), "{keys}");
    }
    for keys in ["qwertyui", "qwertyuipQ", "qwertyuqQ", "qwertyuioP"] {
        let grid = GridKeys {
            recursive_keys: keys.into(),
            ..GridKeys::default()
        };
        assert!(grid.check().is_err(), "{keys}");
    }
}

#[test]
fn snap_uses_visible_results_and_resized_bounds() {
    let mut s = hints_session(
        (0..10)
            .map(|i| target(i, if i == 9 { "设置" } else { "other" }))
            .collect(),
        "as",
        false,
    );
    let p = target(9, "").rect.center();
    assert_eq!(s.snap(p), Some(target(7, "").rect.center()));
    s.start_search("sz".to_owned());
    assert_eq!(s.snap(Point { x: 0, y: 0 }), Some(p));
    s.resize(1600, 1200);
    assert_eq!(
        s.bounds(),
        Rect {
            x: 0,
            y: 0,
            w: 1600,
            h: 1200
        }
    );
    assert_eq!(
        s.snap(p),
        Some(Point {
            x: p.x * 2,
            y: p.y * 2
        })
    );
    s.on_key(Key::Letter('x'));
    assert_eq!(s.snap(p), None);
}

#[test]
fn search_prefers_literal_exact_matches_and_retains_a_manual_selection() {
    let mut s = hints_session(
        ["A.B.", "AB", "Abacus", "Abandon"]
            .into_iter()
            .enumerate()
            .map(|(i, t)| target(i as i32, t))
            .collect(),
        KEYS,
        false,
    );
    s.start_search("ab".to_owned());
    assert_eq!(s.view().cursor, Some(target(1, "").rect));
    for _ in 0..3 {
        s.on_key(Key::Tab);
    }
    assert_eq!(s.view().cursor, Some(target(3, "").rect));
    s.on_key(Key::Letter('a'));
    assert_eq!(s.view().cursor, Some(target(3, "").rect));
    s.on_key(Key::Letter('c'));
    assert_eq!(s.view().cursor, Some(target(2, "").rect));
}

#[test]
fn han_search_uses_the_same_fragment_for_cursor_enter_and_snap_after_resize() {
    let mut item = target(1, "系统设置");
    item.role = "text".into();
    item.rect = Rect {
        x: 20,
        y: 40,
        w: 80,
        h: 20,
    };
    let full = item.rect;
    let mut s = hints_session(vec![item], KEYS, false);
    s.set_ocr_glyphs(
        vec![(
            full,
            vec![
                Rect {
                    x: 20,
                    y: 40,
                    w: 25,
                    h: 20,
                },
                Rect {
                    x: 45,
                    y: 40,
                    w: 25,
                    h: 20,
                },
                Rect {
                    x: 70,
                    y: 42,
                    w: 13,
                    h: 18,
                },
                Rect {
                    x: 83,
                    y: 42,
                    w: 17,
                    h: 18,
                },
            ],
        )],
        None,
    );
    for key in [Key::Symbol('/'), Key::Letter('s'), Key::Letter('z')] {
        assert_eq!(s.on_key(key), Outcome::Continue);
    }
    let found = Rect {
        x: 70,
        y: 42,
        w: 30,
        h: 18,
    };
    assert_eq!(s.view().cursor, Some(found));
    assert_eq!(s.view().badges[0].rect, found);
    assert_eq!(s.snap(Point { x: 0, y: 0 }), Some(found.center()));
    assert_eq!(s.on_key(Key::Enter), Outcome::Select(found.center()));
    s.resize(1600, 1200);
    assert_eq!(
        s.on_key(Key::Enter),
        Outcome::Select(Point { x: 170, y: 102 })
    );
    s.on_key(Key::Escape);
    assert_eq!(
        s.on_key(Key::Letter('a')),
        Outcome::Select(Point { x: 120, y: 100 })
    );
}
