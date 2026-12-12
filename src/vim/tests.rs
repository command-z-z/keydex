use super::*;
use Key::{Arrow, Digit, Enter, Escape, Letter, Symbol};
use Outcome::{Cancel, Continue, Copy, Select};

fn word(text: &str, x: i32, y: i32, w: u32) -> Word {
    Word {
        rect: Rect { x, y, w, h: 12 },
        text: text.into(),
    }
}

fn doc() -> Vim {
    // A slightly uneven baseline, unordered boxes and Chinese OCR fragments.
    Vim::new(vec![
        word("文", 30, 60, 20),
        word("there", 70, 9, 50),
        word("Hello", 10, 10, 50),
        word("go", 10, 35, 20),
        word("中", 10, 60, 20),
    ])
    .unwrap()
}

fn type_keys(vim: &mut Vim, keys: &str) -> Outcome {
    let mut result = Continue;
    for c in keys.chars() {
        assert_eq!(result, Continue);
        let key = match c {
            '0'..='9' => Digit(c as u8 - b'0'),
            '$' => Symbol('$'),
            _ => Letter(c.to_ascii_lowercase()),
        };
        result = vim.handle(key, c.is_ascii_uppercase());
    }
    result
}

#[test]
fn no_usable_words_fails_without_a_cursor() {
    assert!(Vim::new(vec![word(" ", 1, 2, 10), word("text", 1, 2, 0)]).is_err());
}

#[test]
fn ocr_tokens_are_ordered_across_and_down_the_screen() {
    let mut vim = doc();
    assert_eq!(type_keys(&mut vim, "yy"), Copy("Hello there".into()));
    assert_eq!(type_keys(&mut vim, "Gyy"), Copy("中文".into()));
    assert_eq!(
        type_keys(&mut vim, "ggvG$y"),
        Copy("Hello there\ngo\n中文".into())
    );
}

#[test]
fn horizontal_keys_and_arrows_stop_at_line_edges() {
    let mut vim = doc();
    assert_eq!(type_keys(&mut vim, "h2l"), Continue);
    assert_eq!(vim.handle(Enter, false), Select(Point { x: 35, y: 16 }));
    assert_eq!(vim.handle(Arrow('h'), false), Continue);
    assert_eq!(vim.handle(Enter, false), Select(Point { x: 25, y: 16 }));
    assert_eq!(type_keys(&mut vim, "$l"), Continue);
    assert_eq!(vim.handle(Enter, false), Select(Point { x: 115, y: 15 }));
    assert_eq!(type_keys(&mut vim, "0"), Continue);
    assert_eq!(vim.handle(Enter, false), Select(Point { x: 15, y: 16 }));
}

#[test]
fn vertical_keys_preserve_target_x_across_short_lines() {
    let mut vim = doc();
    type_keys(&mut vim, "wj");
    assert_eq!(vim.handle(Enter, false), Select(Point { x: 25, y: 41 }));
    type_keys(&mut vim, "k");
    assert_eq!(vim.handle(Enter, false), Select(Point { x: 75, y: 15 }));
}

#[test]
fn visual_yank_is_inclusive_and_handles_backward_selections() {
    let mut vim = doc();
    assert_eq!(type_keys(&mut vim, "wve"), Continue);
    assert!(!vim.view().highlights.is_empty());
    assert_eq!(type_keys(&mut vim, "y"), Copy("there".into()));
    let mut vim = doc();
    assert_eq!(type_keys(&mut vim, "evby"), Copy("Hello".into()));
    assert_eq!(type_keys(&mut doc(), "y$"), Copy("Hello there".into()));
}

#[test]
fn combined_glyphs_remain_whole_and_cursor_is_inside_small_boxes() {
    let mut vim = Vim::new(vec![word("e\u{301}好", 20, 2, 1)]).unwrap();
    assert_eq!(type_keys(&mut vim, "vy"), Copy("e\u{301}".into()));
    type_keys(&mut vim, "l");
    assert_eq!(vim.view().cursor.unwrap().center().x, 20);
}

#[test]
fn escape_leaves_visual_or_pending_motion_before_exiting() {
    let mut vim = doc();
    type_keys(&mut vim, "v");
    assert_eq!(vim.handle(Escape, false), Continue);
    assert!(vim.view().highlights.is_empty());
    type_keys(&mut vim, "g");
    assert_eq!(vim.handle(Escape, false), Continue);
    assert_eq!(vim.handle(Escape, false), Cancel);
}

#[test]
fn linewise_visual_and_yank_motions_include_whole_rows() {
    let mut vim = doc();
    assert_eq!(type_keys(&mut vim, "wVj"), Continue);
    assert_eq!(vim.view().highlights.len(), 13);
    assert_eq!(type_keys(&mut vim, "y"), Copy("Hello there\ngo".into()));
    assert_eq!(type_keys(&mut doc(), "wyj"), Copy("Hello there\ngo".into()));
    assert_eq!(type_keys(&mut doc(), "2yy"), Copy("Hello there\ngo".into()));
}

#[test]
fn inner_word_and_word_at_end_do_not_drop_the_last_character() {
    assert_eq!(type_keys(&mut doc(), "llyiw"), Copy("Hello".into()));
    assert_eq!(type_keys(&mut doc(), "wlviwy"), Copy("there".into()));
    let mut single = Vim::new(vec![word("last", 0, 0, 16)]).unwrap();
    assert_eq!(type_keys(&mut single, "yw"), Copy("last".into()));
}

#[test]
fn overlapping_ocr_boxes_do_not_place_cursor_on_next_glyph() {
    let mut vim = Vim::new(vec![word("中", 10, 0, 52), word("文", 30, 0, 25)]).unwrap();
    assert!(vim.view().cursor.unwrap().center().x < 30);
    assert_eq!(type_keys(&mut vim, "vly"), Copy("中文".into()));
}

#[test]
fn search_visits_each_literal_match_and_cancels_without_moving() {
    let mut vim = doc();
    type_keys(&mut vim, "/e");
    assert_eq!(vim.view().highlights.len(), 3);
    assert_eq!(vim.handle(Enter, false), Continue);
    assert_eq!(vim.cursor, 1);
    type_keys(&mut vim, "n");
    assert_eq!(vim.cursor, 8);
    type_keys(&mut vim, "N");
    assert_eq!(vim.cursor, 1);
    type_keys(&mut vim, "?e");
    assert_eq!(vim.handle(Enter, false), Continue);
    assert_eq!(vim.cursor, 10);
    type_keys(&mut vim, "/go");
    assert_eq!(vim.handle(Escape, false), Continue);
    assert_eq!(vim.cursor, 10);
}

#[test]
fn jump_labels_move_to_the_word_without_clicking() {
    let mut vim = doc();
    assert_eq!(type_keys(&mut vim, "s"), Continue);
    assert_eq!(vim.view().badges.len(), 5);
    assert_eq!(type_keys(&mut vim, "s"), Continue);
    assert_eq!(vim.handle(Enter, false), Select(Point { x: 75, y: 15 }));
}

#[test]
fn block_visual_yanks_columns_across_lines() {
    let mut vim = doc();
    assert_eq!(vim.handle(Key::Ctrl('v'), false), Continue);
    assert_eq!(type_keys(&mut vim, "jy"), Copy("H\ng".into()));
}

#[test]
fn edits_require_opt_in_and_do_not_send_return() {
    assert_eq!(type_keys(&mut doc(), "x"), Continue);
    let mut vim = doc().with_edit(true);
    assert_eq!(type_keys(&mut vim, "ciwText"), Continue);
    assert_eq!(
        vim.handle(Enter, false),
        Outcome::Edit(Edit {
            at: Point { x: 12, y: 16 },
            expected: "Hello".into(),
            before: 0,
            replace_chars: 5,
            change: Change::Write {
                count: 5,
                text: "Text".into()
            }
        })
    );
    let mut vim = doc().with_edit(true);
    assert_eq!(type_keys(&mut vim, "ais"), Continue);
    assert_eq!(vim.handle(Escape, false), Continue);
    assert_eq!(vim.handle(Escape, false), Cancel);
}

#[test]
fn edit_operations_are_explicit_plans() {
    for (seq, wanted) in [
        ("dd", Change::DeleteLine),
        ("P", Change::Paste),
        ("u", Change::Undo),
        (
            "x",
            Change::Write {
                count: 1,
                text: String::new(),
            },
        ),
        (
            "rZ",
            Change::Write {
                count: 1,
                text: "Z".into(),
            },
        ),
    ] {
        let mut vim = doc().with_edit(true);
        let Outcome::Edit(edit) = type_keys(&mut vim, seq) else {
            panic!("{seq}");
        };
        assert_eq!(edit.change, wanted);
    }
    assert!(matches!(
        doc().with_edit(true).handle(Key::Ctrl('r'), false),
        Outcome::Edit(Edit {
            change: Change::Redo,
            ..
        })
    ));
}

#[test]
fn search_pinyin_across_ocr_fragments() {
    let mut vim = doc();
    type_keys(&mut vim, "/zw");
    assert_eq!(vim.handle(Enter, false), Continue);
    assert_eq!(type_keys(&mut vim, "yy"), Copy("中文".into()));
}

#[test]
fn recording_replays_only_navigation_and_stays_inside_document() {
    let mut vim = doc();
    assert_eq!(type_keys(&mut vim, "qa2lq"), Continue);
    assert_eq!(vim.cursor, 2);
    assert_eq!(type_keys(&mut vim, "@a"), Continue);
    assert_eq!(vim.cursor, 4);
    assert_eq!(type_keys(&mut vim, "."), Continue);
    assert_eq!(vim.cursor, 6);
    assert_eq!(type_keys(&mut vim, "50@@"), Continue);
    assert_eq!(vim.cursor, 10);
}

#[test]
fn read_only_mode_cannot_issue_any_write_plan() {
    for command in [
        "i", "ciw", "a", "x", "dd", "diw", "rK", "P", "p", "u", "C", "R",
    ] {
        assert_eq!(type_keys(&mut doc(), command), Continue);
    }
    assert_eq!(doc().handle(Key::Ctrl('r'), false), Continue);
}

#[test]
fn verify_whole_line_before_deleting_it() {
    let mut vim = doc().with_edit(true);
    let Outcome::Edit(edit) = type_keys(&mut vim, "wdd") else {
        panic!()
    };
    assert_eq!(edit.change, Change::DeleteLine);
    assert_eq!(edit.expected, "Hello there");
    assert_eq!(edit.before, 6);
    assert_eq!(edit.at.y, 15);
}

#[test]
fn invalid_chords_do_not_turn_into_edits() {
    for keys in [
        "yx", "y2x", "yp", "yd", "ya", "yC", "yD", "2dd", "d2d", "2d$", "2C", "dij", "y2p", "v2p",
        "v2d", "v2x", "v2c",
    ] {
        let mut vim = doc().with_edit(true);
        assert_eq!(type_keys(&mut vim, keys), Continue, "{keys}");
        assert!(vim.prompt.is_none(), "{keys}");
    }
    for key in [Enter, Key::Ctrl('r')] {
        let mut vim = doc().with_edit(true);
        type_keys(&mut vim, "y");
        assert_eq!(vim.handle(key, false), Continue);
    }
}

#[test]
fn preserve_operator_counts_without_crossing_lines() {
    for keys in ["2diw", "d2iw"] {
        let mut vim = doc().with_edit(true);
        let Outcome::Edit(edit) = type_keys(&mut vim, keys) else {
            panic!("{keys}")
        };
        assert_eq!(edit.expected, "Hello there", "{keys}");
        assert_eq!(
            edit.change,
            Change::Write {
                count: 11,
                text: String::new()
            }
        );
    }
    for keys in ["3diw", "2d2iw", "d3iw", "3ciw", "2c2iw", "w2ciw"] {
        let mut vim = doc().with_edit(true);
        assert_eq!(type_keys(&mut vim, keys), Continue, "{keys}");
        assert!(vim.prompt.is_none(), "{keys}");
    }
}

#[test]
fn locate_each_phonetic_match_within_ocr_fragments() {
    let mut vim = Vim::new(
        "系统设置系统设置"
            .chars()
            .enumerate()
            .map(|(i, c)| word(&c.to_string(), (i * 16) as i32, 2, 16))
            .collect(),
    )
    .unwrap()
    .with_edit(true);
    type_keys(&mut vim, "/sz");
    assert_eq!(vim.handle(Enter, false), Continue);
    assert_eq!(vim.cursor, 2);
    assert_eq!(vim.matches.ranges, [2..4, 6..8]);
    assert_eq!(type_keys(&mut vim, "yiw"), Copy("设".into()));
    assert_eq!(type_keys(&mut vim, "n"), Continue);
    assert_eq!(vim.cursor, 6);
    let Outcome::Edit(edit) = type_keys(&mut vim, "x") else {
        panic!()
    };
    assert_eq!(edit.expected, "设");
}

#[test]
fn block_selection_uses_screen_positions_in_uneven_rows() {
    let mut vim = Vim::new(vec![
        word("ABCD", 0, 0, 80),
        word("abcdefghi", 0, 22, 90),
        word("XYZ", 0, 44, 60),
    ])
    .unwrap();
    type_keys(&mut vim, "l");
    vim.handle(Key::Ctrl('v'), false);
    type_keys(&mut vim, "jjl");
    assert_eq!(type_keys(&mut vim, "y"), Copy("BC\ncdef\nYZ".into()));
}

#[test]
fn line_character_find_and_repeat_stay_on_the_current_line() {
    let mut vim = doc();
    type_keys(&mut vim, "2fl");
    assert_eq!(vim.cursor, 3);
    type_keys(&mut vim, ",");
    assert_eq!(vim.cursor, 2);
    type_keys(&mut vim, ";");
    assert_eq!(vim.cursor, 3);
    type_keys(&mut vim, "te");
    assert_eq!(vim.cursor, 7);
    type_keys(&mut vim, ";");
    assert_eq!(vim.cursor, 9);
    type_keys(&mut vim, "Th");
    assert_eq!(vim.cursor, 8);
    type_keys(&mut vim, "FH");
    assert_eq!(vim.cursor, 0);
    type_keys(&mut vim, "fg");
    assert_eq!(vim.cursor, 0);
    assert_eq!(type_keys(&mut vim, "yfH"), Continue);
    assert_eq!(type_keys(&mut vim, "yfo"), Copy("Hello".into()));
}

#[test]
fn reread_preserves_commands_but_rebuilds_positions_and_matches() {
    let mut old = doc().with_edit(true);
    type_keys(&mut old, "qalq/go");
    old.handle(Enter, false);
    type_keys(&mut old, "icancel");
    let mut new = Vim::new(vec![word("go home", 40, 10, 70), word("tall", 0, 70, 40)]).unwrap();
    new.carry_from(&mut old);
    new.resume_at(Point { x: 16, y: 71 });
    assert_eq!(new.cursor, 1 + 7);
    assert!(!new.edit);
    assert!(new.prompt.is_none() && new.visual.is_none());
    type_keys(&mut new, "@a");
    assert_eq!(new.cursor, 2 + 7);
    type_keys(&mut new, "n");
    assert_eq!(new.cursor, 0);
    assert_eq!(new.matches.ranges.len(), 1);
    assert_eq!(new.matches.ranges[0], 0..2);
}

#[test]
fn replacement_selects_full_combining_graphemes() {
    let mut vim = Vim::new(vec![word("ae\u{301}x", 4, 4, 30)])
        .unwrap()
        .with_edit(true);
    let Outcome::Edit(edit) = type_keys(&mut vim, "lx") else {
        panic!()
    };
    assert_eq!(edit.before, 1);
    assert_eq!(edit.replace_chars, 2);
}

#[test]
fn named_registers_yank_without_leaving_vim_and_paste_across_captures() {
    let mut old = doc().with_edit(true);
    assert_eq!(type_keys(&mut old, "\"ayiw"), Continue);
    assert_eq!(type_keys(&mut old, "v2l\"by"), Continue);
    assert!(old.visual.is_none());
    for (key, want, before) in [("\"ap", "Hello", 1), ("\"bP", "Hel", 0)] {
        let mut new = doc().with_edit(true);
        new.carry_from(&mut old);
        let Outcome::Edit(edit) = type_keys(&mut new, key) else {
            panic!("{key}")
        };
        assert_eq!(edit.before, before);
        assert_eq!(
            edit.change,
            Change::Write {
                count: 0,
                text: want.into()
            }
        );
        old = new;
    }
}
#[test]
fn named_registers_never_fall_back_to_clipboard_or_authorize_an_invalid_write() {
    for seq in ["\"ap", "\"aP", "\"ax", "\"ayx", "\"ay2y\"ap", "\"ayiw\"cp"] {
        assert_eq!(
            type_keys(&mut doc().with_edit(true), seq),
            Continue,
            "{seq}"
        );
    }
    let mut readonly = doc();
    assert_eq!(type_keys(&mut readonly, "\"ayiw\"ap"), Continue);
    assert_eq!(type_keys(&mut readonly, "yiw"), Copy("Hello".into()));
    let mut editable = doc().with_edit(true);
    type_keys(&mut editable, "\"a");
    assert_eq!(editable.handle(Escape, false), Continue);
    assert_eq!(type_keys(&mut editable, "yiw"), Copy("Hello".into()));
}
#[test]
fn repeat_rebuilds_inner_word_and_rechecks_new_location() {
    let mut old = doc().with_edit(true);
    type_keys(&mut old, "ciwNew");
    assert!(matches!(old.handle(Enter, false), Outcome::Edit(_)));
    let mut new = Vim::new(vec![word("four", 80, 30, 40)])
        .unwrap()
        .with_edit(true);
    new.carry_from(&mut old);
    let Outcome::Edit(repeated) = type_keys(&mut new, ".") else {
        panic!()
    };
    assert_eq!(repeated.at, Point { x: 82, y: 36 });
    assert_eq!(repeated.expected, "four");
    assert_eq!(
        repeated.change,
        Change::Write {
            count: 4,
            text: "New".into()
        }
    );
    let mut readonly = doc();
    readonly.carry_from(&mut new);
    assert_eq!(type_keys(&mut readonly, "."), Continue);
}
#[test]
fn repeat_never_extends_past_the_new_line_or_uses_stale_dd_text() {
    let mut old = doc().with_edit(true);
    assert!(matches!(type_keys(&mut old, "4x"), Outcome::Edit(_)));
    let mut new = doc().with_edit(true);
    new.carry_from(&mut old);
    assert_eq!(type_keys(&mut new, "j."), Continue);
    assert!(matches!(type_keys(&mut new, "dd"), Outcome::Edit(_)));
    let mut current = doc().with_edit(true);
    current.carry_from(&mut new);
    let Outcome::Edit(edit) = type_keys(&mut current, ".") else {
        panic!()
    };
    assert_eq!(edit.expected, "Hello there");
    assert_eq!(edit.change, Change::DeleteLine);
}

#[test]
fn substitute_previews_first_or_all_literal_matches_and_checks_the_whole_line() {
    for (command, result) in [
        (":s/l/x/", "Hexlo there"),
        (":s/l/x/g", "Hexxo there"),
        (":s/l//g", "Heo there"),
    ] {
        let mut vim = doc().with_edit(true);
        type_keys(&mut vim, "w");
        assert_eq!(type_keys(&mut vim, command), Continue);
        assert!(vim.view().status.contains(result), "{}", vim.view().status);
        let Outcome::Edit(edit) = vim.handle(Enter, false) else {
            panic!()
        };
        assert_eq!(edit.expected, "Hello there");
        assert_eq!(edit.before, 6);
        assert_eq!(edit.at.y, 15);
        assert_eq!(serde_json::to_value(edit.change).unwrap()["text"], result);
    }
}
#[test]
fn substitute_captures_invalid_input_without_running_ordinary_commands() {
    for seq in [
        ":dd",
        ":x",
        ":s///",
        ":s//d/g",
        ":s/l/x/gg",
        ":s/l/x/i",
        ":s/l/x",
        ":s/l/x/gdd",
        ":s/xyz/d/",
        ":s/l/l/",
        "v:s/l/d/",
        "2:s/e/d/",
        "y:s/e/d/",
    ] {
        let mut vim = doc().with_edit(true);
        assert_eq!(type_keys(&mut vim, seq), Continue, "{seq}");
        assert_eq!(vim.handle(Enter, false), Continue, "{seq}");
        assert_eq!(type_keys(&mut vim, "dd"), Continue, "{seq}");
        assert_eq!(vim.handle(Escape, false), Continue);
    }
    let mut readonly = doc();
    assert_eq!(type_keys(&mut readonly, ":s/l/x/g"), Continue);
    assert_eq!(readonly.handle(Enter, false), Continue);
    let mut edit = doc().with_edit(true);
    type_keys(&mut edit, ":s/l/x/g");
    assert_eq!(edit.handle(Escape, false), Continue);
    assert_eq!(edit.handle(Escape, false), Cancel);
}

#[test]
fn substitute_rejects_oversized_results_and_does_not_replay_old_text() {
    let mut vim = Vim::new(vec![word(&"a".repeat(512), 0, 0, 520)])
        .unwrap()
        .with_edit(true);
    assert_eq!(type_keys(&mut vim, ":s/a/bbb/g"), Continue);
    assert_eq!(vim.handle(Enter, false), Continue);
    let mut old = doc().with_edit(true);
    type_keys(&mut old, ":s/l/x/g");
    assert!(matches!(old.handle(Enter, false), Outcome::Edit(_)));
    let mut next = doc().with_edit(true);
    next.carry_from(&mut old);
    assert_eq!(type_keys(&mut next, "j."), Continue);
}

#[test]
fn substitute_preserves_newlines_treats_metacharacters_literally_and_never_splits_a_glyph() {
    let mut vim = Vim::new(vec![
        word("a.b.c", 0, 2, 40),
        word("cafe\u{301}", 0, 20, 40),
    ])
    .unwrap()
    .with_edit(true);
    type_keys(&mut vim, ":s/./&/g");
    let Outcome::Edit(edit) = vim.handle(Enter, false) else {
        panic!()
    };
    assert_eq!(edit.expected, "a.b.c");
    assert_eq!(serde_json::to_value(edit.change).unwrap()["text"], "a&b&c");
    type_keys(&mut vim, "j:s/e/a/g");
    assert_eq!(vim.handle(Enter, false), Continue);
}

#[test]
fn substitute_preview_shows_the_match_near_the_end_of_a_long_line() {
    let text = format!("{} cat", "中".repeat(72));
    let mut vim = Vim::new(vec![word(&text, 0, 0, 750)])
        .unwrap()
        .with_edit(true);
    type_keys(&mut vim, ":s/cat/dog/");
    let view = vim.view();
    assert!(
        view.status.contains("...中") && view.status.contains(" dog]"),
        "{}",
        view.status
    );
    assert_eq!(view.highlights.len(), 3);
}

#[test]
fn a_change_never_commits_a_silently_truncated_replacement() {
    for prefix in ["ciw", "i", "a", "R"] {
        let mut vim = doc().with_edit(true);
        type_keys(&mut vim, prefix);
        for _ in 0..1023 {
            assert_eq!(vim.handle(Letter('a'), false), Continue);
        }
        // The last, three-byte character cannot fit in the edit buffer.
        assert_eq!(vim.handle(Symbol('文'), false), Continue);
        assert!(matches!(vim.handle(Enter, false), Continue), "{prefix}");
        assert_eq!(type_keys(&mut vim, "dd"), Continue);
        assert_eq!(vim.handle(Escape, false), Continue);
        assert_eq!(type_keys(&mut vim, "yy"), Copy("Hello there".into()));
    }
}

#[test]
fn a_change_can_still_commit_at_the_exact_byte_limit() {
    let mut vim = doc().with_edit(true);
    type_keys(&mut vim, "ciw");
    for _ in 0..1021 {
        vim.handle(Letter('a'), false);
    }
    vim.handle(Symbol('文'), false);
    assert!(matches!(vim.handle(Enter, false), Outcome::Edit(Edit {
        change: Change::Write {text,..}, ..
    }) if text.ends_with('文') && text.len() == 1024));
}
