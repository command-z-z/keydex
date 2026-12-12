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
