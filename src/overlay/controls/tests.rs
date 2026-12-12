use super::*;
use crate::session::{Mode, Rect};
use Input::{Press, SpaceUp};
use Key::{Enter, Escape, Letter, Space, Tab};

fn hints(default: Action) -> Controls {
    let targets = [100, 200, 300].map(|x| Rect {
        x,
        y: 50,
        w: 20,
        h: 20,
    });
    // With two letters the three labels are A, SA, SS.
    let session = Session::new(Mode::Hints, 900, 450, targets.to_vec(), "as", false).unwrap();
    Controls::new(session, default, false)
}

fn modifiers(shift: bool, ctrl: bool, alt: bool) -> Input {
    Input::Modifiers(Modifiers {
        shift,
        ctrl,
        alt,
        ..Default::default()
    })
}

const SA: Point = Point { x: 210, y: 60 };

#[test]
fn select_with_final_key_and_wait_for_release() {
    for (held, release, expected) in [
        (
            modifiers(true, false, false),
            modifiers(false, false, false),
            Action::RightClick,
        ),
        (
            modifiers(false, true, false),
            modifiers(false, false, false),
            Action::MiddleClick,
        ),
        (
            modifiers(false, false, true),
            modifiers(false, false, false),
            Action::DoubleClick,
        ),
        (Press(Space), SpaceUp, Action::MoveMouse),
    ] {
        let mut controls = hints(Action::LeftClick);
        for input in [Press(Letter('s')), held, Press(Letter('a'))] {
            assert_eq!(controls.handle(input), Continue(()));
        }
        assert!(controls.view().status.contains("Release"));
        assert_eq!(controls.handle(release), Break(Some((SA, expected))));
    }
}

#[test]
fn releasing_before_completion_restores_cli_default() {
    for default in [Action::LeftClick, Action::MoveMouse] {
        let mut controls = hints(default);
        for input in [
            modifiers(true, false, false),
            Press(Letter('s')),
            modifiers(false, false, false),
        ] {
            assert_eq!(controls.handle(input), Continue(()));
        }
        assert_eq!(
            controls.handle(Press(Letter('a'))),
            Break(Some((SA, default)))
        );
    }
}

#[test]
fn tap_space_resets_but_chording_space_preserves_progress() {
    let mut controls = hints(Action::LeftClick);
    for input in [Press(Letter('s')), Press(Space), SpaceUp] {
        assert_eq!(controls.handle(input), Continue(()));
    }
    assert_eq!(controls.view().badges.len(), 3);
    for input in [Press(Space), Press(Letter('s')), SpaceUp] {
        assert_eq!(controls.handle(input), Continue(()));
    }
    assert_eq!(
        controls.handle(Press(Letter('a'))),
        Break(Some((SA, Action::LeftClick)))
    );
}

#[test]
fn shortcut_and_conflicting_modifiers_do_not_select_a_target() {
    let mut controls = hints(Action::LeftClick);
    let shortcut = Input::Modifiers(Modifiers {
        logo: true,
        shift: true,
        ..Default::default()
    });
    for input in [
        shortcut,
        Press(Letter('a')),
        modifiers(true, true, false),
        Press(Letter('a')),
        modifiers(false, false, false),
        Press(Letter('s')),
    ] {
        assert_eq!(controls.handle(input), Continue(()));
    }
    assert_eq!(
        controls.handle(Press(Letter('a'))),
        Break(Some((SA, Action::LeftClick)))
    );
}

#[test]
fn pending_selection_can_be_cancelled() {
    let mut controls = hints(Action::LeftClick);
    assert_eq!(controls.handle(modifiers(true, false, false)), Continue(()));
    assert_eq!(controls.handle(Press(Letter('a'))), Continue(()));
    assert_eq!(controls.handle(Press(Escape)), Break(None));
}

#[test]
fn preview_and_action_follow_mode_switch_and_enter() {
    let mut controls = hints(Action::MoveMouse);
    controls.preview = true;
    for input in [Press(Tab), Press(Tab), modifiers(false, true, false)] {
        assert_eq!(controls.handle(input), Continue(()));
        assert!(controls.view().status.contains("PREVIEW"));
    }
    assert!(controls.view().status.contains("Middle click"));
    assert_eq!(controls.handle(Press(Enter)), Continue(()));
    // Pressing another modifier while waiting must not change the chosen action.
    assert_eq!(controls.handle(modifiers(true, false, false)), Continue(()));
    assert_eq!(
        controls.handle(modifiers(false, false, false)),
        Break(Some((Point { x: 450, y: 225 }, Action::MiddleClick)))
    );
}

#[test]
fn drag_waits_for_a_second_choice_without_clicking() {
    let mut c = hints(Action::Drag);
    assert_eq!(c.handle(Press(Letter('a'))), Continue(()));
    assert_eq!(c.from, Some(Point { x: 110, y: 60 }));
    assert_eq!(c.handle(Press(Letter('s'))), Continue(()));
    assert_eq!(
        c.handle(Press(Letter('a'))),
        Break(Some((SA, Action::Drag)))
    );
}

#[test]
fn escape_leaves_search_before_closing_overlay() {
    let mut c = hints(Action::LeftClick);
    assert_eq!(c.handle(Press(Key::Symbol('/'))), Continue(()));
    assert_eq!(c.handle(Press(Escape)), Continue(()));
    assert_eq!(c.handle(Press(Escape)), Break(None));
}

#[test]
fn fine_adjustment_waits_for_enter_and_moves_one_pixel() {
    let mut c = hints(Action::LeftClick);
    for key in [
        Key::Symbol('.'),
        Letter('a'),
        Key::Arrow('l'),
        Key::Arrow('k'),
    ] {
        assert_eq!(c.handle(Press(key)), Continue(()));
    }
    assert!(!c.idle());
    assert_eq!(
        c.handle(Press(Enter)),
        Break(Some((Point { x: 111, y: 59 }, Action::LeftClick)))
    );
}

#[test]
fn arrows_adjust_bisect_center_without_auto_selecting() {
    let mut c = hints(Action::MoveMouse);
    for key in [Tab, Tab, Letter('h'), Key::Arrow('k')] {
        assert_eq!(c.handle(Press(key)), Continue(()));
    }
    assert_eq!(
        c.handle(Press(Enter)),
        Break(Some((Point { x: 225, y: 224 }, Action::MoveMouse)))
    );
}

#[test]
fn fine_adjustment_bounds_and_escape_do_not_inject_a_click() {
    let mut c = hints(Action::LeftClick);
    for key in [Key::Symbol('.'), Letter('a')] {
        assert_eq!(c.handle(Press(key)), Continue(()));
    }
    for _ in 0..140 {
        assert_eq!(c.handle(Press(Key::Arrow('h'))), Continue(()));
    }
    assert_eq!(c.view().cursor.unwrap().center().x, 0);
    assert_eq!(c.handle(Press(Escape)), Break(None));
}

#[test]
fn snap_to_closest_hint_is_explicit() {
    let mut c = hints(Action::LeftClick);
    for key in [Key::Symbol('.'), Letter('a'), Key::Arrow('l'), Tab] {
        assert_eq!(c.handle(Press(key)), Continue(()));
    }
    assert_eq!(
        c.handle(Press(Enter)),
        Break(Some((Point { x: 110, y: 60 }, Action::LeftClick)))
    );
}

#[test]
fn latched_modifier_click_can_be_toggled_off_before_selecting() {
    for (sym, action) in [
        (super::super::Keysym::F2, Action::CtrlClick),
        (super::super::Keysym::F3, Action::ShiftClick),
        (super::super::Keysym::F4, Action::AltClick),
    ] {
        let key = super::super::key_for(sym).expect("modifier shortcut");
        for times in 1..=2 {
            let mut c = hints(Action::LeftClick);
            for _ in 0..times {
                assert_eq!(c.handle(Press(key)), Continue(()));
            }
            assert_eq!(
                c.handle(Press(Letter('a'))),
                Break(Some((
                    Point { x: 110, y: 60 },
                    if times == 1 {
                        action
                    } else {
                        Action::LeftClick
                    }
                )))
            );
        }
    }
}

#[test]
fn fine_adjustment_only_offers_snap_with_targets() {
    let session = Session::new(Mode::Grid, 900, 450, vec![], "as", false).unwrap();
    let mut c = Controls::new(session, Action::LeftClick, false);
    assert!(c.view().status.contains(".: fine"));
    assert_eq!(c.handle(Press(Key::Arrow('k'))), Continue(()));
    assert!(!c.view().status.contains("snap"));
    let mut c = hints(Action::MoveMouse);
    assert_eq!(c.handle(Press(Key::Arrow('k'))), Continue(()));
    assert!(c.view().status.contains("snap"));
}
