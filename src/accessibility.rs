//! Resolve controls by process and frame geometry. Only use accessible names
//! for searching, never values entered in a field.

mod native;

use std::{cmp::Reverse, fs};

use anyhow::Result;

use crate::session::{Rect, Target};
use native::{Extents, Node, States};

// Stable AT-SPI wire IDs from atspi-constants.h. Some toolkits report an
// editable text field as TEXT instead of ENTRY.
mod state {
    pub const ACTIVE: u32 = 1;
    pub const DEFUNCT: u32 = 6;
    pub const EDITABLE: u32 = 7;
    pub const ENABLED: u32 = 8;
    pub const FOCUSED: u32 = 12;
    pub const READ_ONLY: u32 = 43;
    pub const ICONIFIED: u32 = 15;
    pub const SENSITIVE: u32 = 24;
    pub const SHOWING: u32 = 25;
    pub const VISIBLE: u32 = 30;
}

fn interactive(role: u32, editable: bool) -> bool {
    match role {
        7 | 8 | 11 => true,        // checkbox, check menu item, combo box
        32 | 33 | 35 | 37 => true, // list item, menu, menu item, page tab
        40 | 43..=45 => true,      // password, button, radio button/item
        51 | 52 | 56 => true,      // slider, spin button, table cell
        61 => editable,            // text
        62 | 79 | 88 | 91 => true, // toggle, entry, link, tree item
        129 | 130 => true,         // menu button, switch
        _ => false,
    }
}

/// Only consider related processes for applications with a separate
/// accessibility bridge. Never substitute an unrelated ACTIVE application.
fn is_descendant(mut pid: u32, ancestor: u32) -> bool {
    for _ in 0..4 {
        if pid <= 1 {
            break;
        }
        let Ok(status) = fs::read_to_string(format!("/proc/{pid}/status")) else {
            break;
        };
        let Some(parent) = status
            .lines()
            .find_map(|line| line.strip_prefix("PPid:")?.trim().parse::<u32>().ok())
        else {
            break;
        };
        if parent == ancestor {
            return true;
        }
        pid = parent;
    }
    false
}

fn visible(states: &States) -> bool {
    states.has(state::SHOWING) && states.has(state::VISIBLE) && !states.has(state::DEFUNCT)
}

fn frame_rank(
    window: Rect,
    exact_pid: bool,
    active: bool,
    extents: Option<Extents>,
) -> Option<(bool, bool, Reverse<u32>)> {
    if !exact_pid && !active {
        return None;
    }
    // An app can keep an old frame marked ACTIVE. Reject incompatible
    // geometry even for the same PID, allowing for client-side decorations.
    let error = match extents {
        Some(r) if r.width > 0 && r.height > 0 => {
            let dw = (r.width as u32).abs_diff(window.w);
            let dh = (r.height as u32).abs_diff(window.h);
            if dw.max(dh) > 32 {
                return None;
            }
            dw + dh
        }
        _ if exact_pid && active => u32::MAX,
        _ => return None,
    };
    Some((exact_pid, active, Reverse(error)))
}

fn focused_frame(pid: u32, window: Rect) -> Result<Option<Node>> {
    let desktop = Node::desktop()?;
    let mut candidates = Vec::new();
    for app in desktop.children(512) {
        let owner = app.pid();
        let exact = owner == pid;
        if owner <= 1 || !(exact || is_descendant(owner, pid) || is_descendant(pid, owner)) {
            continue;
        }
        for frame in app.children(128) {
            let Some(states) = frame.states() else {
                continue;
            };
            if !visible(&states) || states.has(state::ICONIFIED) {
                continue;
            }
            if let Some(rank) =
                frame_rank(window, exact, states.has(state::ACTIVE), frame.extents())
            {
                candidates.push((rank, frame));
            }
        }
    }
    candidates.sort_by_key(|(rank, _)| *rank);
    let Some((rank, frame)) = candidates.pop() else {
        return Ok(None);
    };
    // Two equally plausible windows of one process are unsafe to guess.
    Ok(candidates
        .last()
        .is_none_or(|(other, _)| *other != rank)
        .then_some(frame))
}

/// Clip in window coordinates before adding the monitor-local origin, so
/// the click lands in the visible part even for a partially clipped row.
fn position(bounds: Extents, window: Rect) -> Option<Rect> {
    let axis = |start: i32, length: i32, origin: i32, limit: u32| {
        let left = i64::from(start).max(0);
        let right = (i64::from(start) + i64::from(length)).min(i64::from(limit));
        if right - left < 3 {
            return None;
        }
        Some((
            (i64::from(origin) + left).try_into().ok()?,
            (right - left) as u32,
        ))
    };
    let (x, w) = axis(bounds.x, bounds.width, window.x, window.w)?;
    let (y, h) = axis(bounds.y, bounds.height, window.y, window.h)?;
    Some(Rect { x, y, w, h })
}

fn collect(node: &Node, window: Rect, depth: u8, remaining: &mut i32, targets: &mut Vec<Target>) {
    if depth == 0 || *remaining == 0 {
        return;
    }
    for child in node.children(*remaining) {
        *remaining -= 1;
        let role = child.role();
        if interactive(role, true)
            && let Some(states) = child.states()
            && visible(&states)
            // GTK 4 exposes SENSITIVE rather than ENABLED for live controls.
            && (states.has(state::SENSITIVE) || states.has(state::ENABLED))
            && interactive(role, states.has(state::EDITABLE))
            && let Some(bounds) = child.extents()
            && let Some(rect) = position(bounds, window)
        {
            let kind = match role {
                7 => "checkbox",
                8 | 33 | 35 | 45 => "menu",
                11 => "combo",
                32 => "item",
                37 => "tab",
                40 | 61 | 79 => "entry",
                44 => "radio",
                51 => "slider",
                52 => "spin",
                56 => "cell",
                88 => "link",
                91 => "tree",
                130 => "switch",
                _ => "button",
            };
            let text = if role == 40 {
                String::new()
            } else {
                child.name()
            };
            targets.push(Target {
                rect,
                text,
                role: kind.into(),
            });
        }
        collect(&child, window, depth - 1, remaining, targets);
        if *remaining == 0 {
            break;
        }
    }
}

pub fn detect(pid: u32, window: Rect) -> Result<Vec<Target>> {
    let mut targets = Vec::new();
    if pid > 1
        && let Some(frame) = focused_frame(pid, window)?
    {
        // Both bounds are needed for huge documents and malformed trees.
        let mut remaining = 4096;
        collect(&frame, window, 48, &mut remaining, &mut targets);
    }
    Ok(targets)
}

#[derive(Clone, Copy)]
pub enum LineEdit {
    Delete,
    Substitute,
}

#[derive(Clone, Copy)]
pub struct EditCheck<'a> {
    pub text: &'a str,
    pub before: usize,
    pub line: Option<LineEdit>,
    pub replace_chars: usize,
}

/// Keep the original AT-SPI object alive across the click. A second control
/// in the same window (even at the same coordinates) cannot authorize a write.
pub struct EditTarget {
    node: Node,
    bounds: Rect,
}

fn edit_bounds(node: &Node, window: Rect, focused: bool) -> Option<Rect> {
    if !matches!(node.role(), 61 | 77 | 79 | 94) {
        return None;
    }
    let states = node.states()?;
    if visible(&states)
        && states.has(state::EDITABLE)
        && !states.has(state::READ_ONLY)
        && (states.has(state::SENSITIVE) || states.has(state::ENABLED))
        && (!focused || states.has(state::FOCUSED))
    {
        return position(node.extents()?, window);
    }
    None
}

impl EditTarget {
    pub fn focused(&self, window: Rect) -> bool {
        self.node.refresh();
        edit_bounds(&self.node, window, true) == Some(self.bounds)
    }

    pub fn prepare(&self, window: Rect, check: EditCheck<'_>) -> bool {
        self.focused(window) && self.node.prepare_edit(check)
    }
}

/// Password, terminal and generic container roles cannot authorize editing.
pub fn edit_target(
    pid: u32,
    window: Rect,
    point: crate::session::Point,
) -> Result<Option<EditTarget>> {
    fn visit(
        node: &Node,
        window: Rect,
        point: crate::session::Point,
        remaining: &mut i32,
        depth: u8,
    ) -> Option<EditTarget> {
        if depth == 0 {
            return None;
        }
        for child in node.children(*remaining) {
            if *remaining == 0 {
                break;
            }
            *remaining -= 1;
            if matches!(child.role(), 40 | 60) {
                continue;
            }
            if let Some(bounds) = edit_bounds(&child, window, false)
                && point.x >= bounds.x
                && point.y >= bounds.y
                && point.x.abs_diff(bounds.x) < bounds.w
                && point.y.abs_diff(bounds.y) < bounds.h
            {
                return Some(EditTarget {
                    node: child,
                    bounds,
                });
            }
            if let Some(target) = visit(&child, window, point, remaining, depth - 1) {
                return Some(target);
            }
        }
        None
    }
    let Some(frame) = focused_frame(pid, window)? else {
        return Ok(None);
    };
    Ok(visit(&frame, window, point, &mut 4096, 48))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect {
        x: -40,
        y: 17,
        w: 300,
        h: 200,
    };

    fn at(x: i32, y: i32, width: i32, height: i32) -> Option<(i32, i32, u32, u32)> {
        position(
            Extents {
                x,
                y,
                width,
                height,
            },
            WINDOW,
        )
        .map(|r| (r.x, r.y, r.w, r.h))
    }

    #[test]
    fn translates_and_clips_to_visible_part() {
        assert_eq!(at(60, 10, 10, 40), Some((20, 27, 10, 40)));
        assert_eq!(at(-8, 177, 60, 100), Some((-40, 194, 52, 23)));
    }

    #[test]
    fn ignores_hidden_tiny_and_broken_bounds() {
        assert_eq!(at(300, 30, 60, 40), None);
        assert_eq!(at(1, 2, 10, -2), None);
        assert_eq!(at(298, 0, 20, 20), None);
        assert_eq!(at(i32::MIN, 5, i32::MAX, 40), None);
        assert_eq!(at(i32::MAX, 5, 2, 40), None);
    }

    #[test]
    fn static_text_is_not_an_entry() {
        assert!(interactive(61, true));
        assert!(!interactive(61, false));
        assert!(interactive(43, false));
        assert!(!interactive(23, false));
    }

    #[test]
    fn stale_or_background_bridge_frames_are_rejected() {
        let frame = Some(Extents {
            x: 0,
            y: 0,
            width: 300,
            height: 200,
        });
        let stale = Some(Extents {
            x: 0,
            y: 0,
            width: 600,
            height: 400,
        });
        assert!(frame_rank(WINDOW, true, true, stale).is_none());
        assert!(frame_rank(WINDOW, false, false, frame).is_none());
        assert!(frame_rank(WINDOW, false, true, frame).is_some());
        // GTK 4 may omit ACTIVE even for the focused window.
        assert!(frame_rank(WINDOW, true, false, frame).is_some());
    }
}
