use super::motion::interpolate;
use super::*;
use Action::*;

#[test]
fn native_shortcuts_are_modified_left_clicks() {
    for (action, modifier) in [
        (CtrlClick, "Control"),
        (ShiftClick, "Shift"),
        (AltClick, "Mod1"),
    ] {
        assert_eq!(action.modifier(), Some(modifier));
        assert_eq!(action.button(), LEFT);
        assert_eq!(action.count(), 1);
    }
    assert_eq!(MiddleClick.button(), MIDDLE);
    assert_eq!(TripleClick.count(), 3);
    assert_eq!(DoubleClick.count(), 2);
    assert_eq!(MoveMouse.count(), 0);
}

#[test]
fn drag_variants_have_one_distinct_button_and_never_click() {
    for (drag, ordinary) in [
        (Drag, LeftClick),
        (BoxSelect, LeftClick),
        (DragRight, RightClick),
        (DragMiddle, MiddleClick),
    ] {
        assert!(drag.is_drag());
        assert!(!ordinary.is_drag());
        assert_eq!(drag.button(), ordinary.button());
        assert_eq!(drag.count(), 0);
    }
}

#[test]
fn interpolation_tracks_reversed_axes_and_finishes_exactly() {
    let a = (1, 710);
    let b = (839, 2);
    assert_eq!(interpolate(a, b, 0.), a);
    assert_eq!(interpolate(a, b, 0.5), (420, 356));
    assert_eq!(interpolate(a, b, 1.), b);
    let mut prev = a;
    for step in 1..=100 {
        let point = interpolate(a, b, f64::from(step) / 100.);
        assert!(point.0 >= prev.0 && point.1 <= prev.1);
        prev = point;
    }
    assert_eq!(prev, b);
}

#[test]
fn global_motion_coordinates_accept_negative_monitor_offsets() {
    let target = Target {
        pos: (1500, 100),
        extent: (2048, 768),
    };
    let global_end = Point { x: 476, y: 100 };
    assert_eq!(
        target.origin(global_end, Point { x: -400, y: 60 }),
        Some((624, 60))
    );
    assert_eq!(target.origin(global_end, Point { x: 1024, y: 60 }), None);
}

#[test]
fn smooth_wheel_preserves_each_signed_axis_and_limits_frame_count() {
    for (dx, dy) in [(1, 0), (0, -1), (-6, 0), (100, -3), (-9900, 9900)] {
        let steps: Vec<_> = wheel_frames(dx, dy).collect();
        assert!((2..=10).contains(&steps.len()));
        let (mut x, mut y) = (0., 0.);
        for (d, e) in steps {
            assert!(d * dx as f64 >= 0. && e * dy as f64 >= 0.);
            x += d;
            y += e;
        }
        assert_eq!((x, y), (15. * dx as f64, 15. * dy as f64));
    }
    assert!(wheel_frames(0, 0).next().is_none());
}
