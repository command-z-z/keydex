//! All compositor positions are global logical pixels. Detection and the
//! overlay use local coordinates, converted back exactly once on selection.
use crate::session::{Point, Rect, Target};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    pub name: String,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Desktop {
    pub output: String,
    pub screen: Rect,
    bounds: Rect,
    pub outputs: Vec<Display>,
}

#[derive(Deserialize)]
struct Monitor {
    name: String,
    #[serde(flatten)]
    geometry: Rect,
    scale: f64,
    transform: u8,
    focused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub pid: u32,
    id: u64,
    pub rect: Rect,
}

fn sway() -> bool {
    std::env::var_os("SWAYSOCK").is_some()
        && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none()
}

fn query(program: &str, args: &[&str]) -> Result<Vec<u8>> {
    let out = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("cannot run {program}"))?;
    ensure!(
        out.status.success(),
        "{program} failed. Run Keydex inside your desktop session"
    );
    Ok(out.stdout)
}

impl Desktop {
    pub fn current() -> Result<Self> {
        if sway() {
            #[derive(Deserialize)]
            struct Output {
                name: String,
                rect: Rect,
                active: bool,
                focused: bool,
            }
            let outputs: Vec<Output> =
                serde_json::from_slice(&query("swaymsg", &["-r", "-t", "get_outputs"])?)?;
            return Self::layout(
                outputs
                    .into_iter()
                    .filter(|o| o.active)
                    .map(|o| (o.name, o.rect, o.focused)),
            );
        }
        Self::parse(&query("hyprctl", &["-j", "monitors"])?)
    }
    fn parse(bytes: &[u8]) -> Result<Self> {
        let monitors: Vec<Monitor> =
            serde_json::from_slice(bytes).context("invalid Hyprland monitor data")?;
        let mut outputs = Vec::new();
        for m in monitors {
            let mut r = m.geometry;
            ensure!(
                m.scale.is_finite() && m.scale > 0.0,
                "invalid monitor scale"
            );
            if m.transform % 2 == 1 {
                std::mem::swap(&mut r.w, &mut r.h);
            }
            r.w = (f64::from(r.w) / m.scale).round() as u32;
            r.h = (f64::from(r.h) / m.scale).round() as u32;
            outputs.push((m.name, r, m.focused));
        }
        Self::layout(outputs)
    }

    fn layout(outputs: impl IntoIterator<Item = (String, Rect, bool)>) -> Result<Self> {
        let mut selected = None;
        let mut displays = Vec::new();
        let (mut x, mut y, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for (name, r, focused) in outputs {
            ensure!(
                !name.is_empty() && (1..=65535).contains(&r.w) && (1..=65535).contains(&r.h),
                "invalid output dimensions"
            );
            x = x.min(r.x);
            y = y.min(r.y);
            right = right.max(
                r.x.checked_add_unsigned(r.w)
                    .context("output position overflow")?,
            );
            bottom = bottom.max(
                r.y.checked_add_unsigned(r.h)
                    .context("output position overflow")?,
            );
            displays.push(Display {
                name: name.clone(),
                rect: r,
            });
            if focused {
                selected = Some((name, r));
            }
        }
        let (output, screen) = selected.context("no focused output")?;
        displays.sort_by(|a, b| (a.rect.x, a.rect.y, &a.name).cmp(&(b.rect.x, b.rect.y, &b.name)));
        Ok(Self {
            outputs: displays,
            output,
            screen,
            bounds: Rect {
                x,
                y,
                w: right.abs_diff(x),
                h: bottom.abs_diff(y),
            },
        })
    }

    pub fn on_output(&self, name: &str) -> Result<Self> {
        let display = self
            .outputs
            .iter()
            .find(|d| d.name == name)
            .context("unknown output")?;
        Ok(Self {
            output: name.to_owned(),
            screen: display.rect,
            ..self.clone()
        })
    }

    pub fn window(&self) -> Result<Option<Window>> {
        let (pid, id, mut rect) = if sway() {
            let tree: serde_json::Value =
                serde_json::from_slice(&query("swaymsg", &["-r", "-t", "get_tree"])?)?;
            let Some(node) = focused_node(&tree) else {
                return Ok(None);
            };
            let mut r: Rect = serde_json::from_value(node["rect"].clone())?;
            let child: Rect = serde_json::from_value(node["window_rect"].clone())?;
            r.x += child.x;
            r.y += child.y;
            r.w = child.w;
            r.h = child.h;
            (
                serde_json::from_value(node["pid"].clone())?,
                node["id"].as_u64().context("no Sway window ID")?,
                r,
            )
        } else {
            hypr_window(&query("hyprctl", &["-j", "activewindow"])?)?
        };
        if pid <= 1 || rect.w == 0 || rect.h == 0 {
            return Ok(None);
        }
        rect.x -= self.screen.x;
        rect.y -= self.screen.y;
        Ok(Some(Window { pid, id, rect }))
    }

    pub fn pointer_position(&self, p: Point) -> Result<(u32, u32, u32, u32)> {
        let s = self.screen;
        ensure!(
            p.x >= 0 && p.y >= 0 && (p.x as u32) < s.w && (p.y as u32) < s.h,
            "selection outside output"
        );
        let b = self.bounds;
        Ok((
            (s.x + p.x).abs_diff(b.x),
            (s.y + p.y).abs_diff(b.y),
            b.w,
            b.h,
        ))
    }

    pub fn targets(&self, bytes: &[u8]) -> Result<Vec<Target>> {
        #[derive(Deserialize)]
        struct Targets {
            hints: Vec<Target>,
        }
        let data: Targets = serde_json::from_slice(bytes)
            .context("expected JSON with a hints array of x, y, width, height")?;
        let screen = self.screen;
        Ok(data
            .hints
            .into_iter()
            .filter_map(|t| {
                let r = t.rect;
                let x = r.x.checked_sub(screen.x)?;
                let y = r.y.checked_sub(screen.y)?;
                let cx = x.checked_add((r.w / 2) as i32)?;
                let cy = y.checked_add((r.h / 2) as i32)?;
                (r.w > 0
                    && r.h > 0
                    && (0..screen.w as i32).contains(&cx)
                    && (0..screen.h as i32).contains(&cy))
                .then_some(Target {
                    rect: Rect { x, y, ..r },
                    ..t
                })
            })
            .collect())
    }
}

fn hypr_window(data: &[u8]) -> Result<(u32, u64, Rect)> {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Active {
        pid: u32,
        address: String,
        at: [i32; 2],
        size: [u32; 2],
    }
    let Active {
        pid,
        address,
        at: [x, y],
        size: [w, h],
    } = serde_json::from_slice(data)?;
    let id = if pid == 0 {
        0
    } else {
        u64::from_str_radix(address.trim_start_matches("0x"), 16)
            .context("invalid Hyprland window address")?
    };
    Ok((pid, id, Rect { x, y, w, h }))
}

pub fn app_id() -> Result<Option<String>> {
    let id = if sway() {
        let tree: serde_json::Value =
            serde_json::from_slice(&query("swaymsg", &["-r", "-t", "get_tree"])?)?;
        focused_node(&tree)
            .and_then(|win| {
                win["app_id"]
                    .as_str()
                    .or_else(|| win["window_properties"]["class"].as_str())
            })
            .map(str::to_owned)
    } else {
        let win: serde_json::Value =
            serde_json::from_slice(&query("hyprctl", &["-j", "activewindow"])?)?;
        win["class"].as_str().map(str::to_owned)
    };
    Ok(id)
}

fn focused_node(node: &serde_json::Value) -> Option<&serde_json::Value> {
    if node["focused"] == true && node["pid"].is_u64() {
        return Some(node);
    }
    ["nodes", "floating_nodes"]
        .iter()
        .flat_map(|key| node[*key].as_array().into_iter().flatten())
        .find_map(focused_node)
}
#[cfg(test)]
mod tests {
    use super::*;
    const MONITORS:&[u8]=br#"[
        {"name":"left","x":-1080,"y":-50,"width":1920,"height":1080,"transform":1,"scale":1,"focused":false},
        {"name":"main","x":0,"y":32,"width":3840,"height":2160,"transform":0,"scale":1.5,"focused":true}
    ]"#;
    #[test]
    fn pointer_coordinates_span_all_outputs_with_scale_rotation_and_offsets() {
        let desk = Desktop::parse(MONITORS).unwrap();
        assert_eq!(
            desk.screen,
            Rect {
                x: 0,
                y: 32,
                w: 2560,
                h: 1440
            }
        );
        assert_eq!(
            desk.pointer_position(Point { x: 100, y: 90 }).unwrap(),
            (1180, 172, 3640, 1920)
        );
        assert!(desk.pointer_position(Point { x: -1, y: 4 }).is_err());
        assert!(desk.pointer_position(Point { x: 100, y: 1440 }).is_err());
    }
    #[test]
    fn neru_targets_are_global_and_offscreen_centers_are_discarded() {
        let d = Desktop::parse(MONITORS).unwrap();
        let result=d.targets(br#"{"hints":[{"x":123,"y":45,"width":10,"height":20,"label":"unused"},{"x":-12,"y":40,"width":20,"height":20}]}"#).unwrap();
        assert_eq!(
            result.iter().map(|t| t.rect).collect::<Vec<_>>(),
            [Rect {
                x: 123,
                y: 13,
                w: 10,
                h: 20
            }]
        );
        assert!(d.targets(br#"{"hints":[{"x":0}]}"#).is_err());
    }
    #[test]
    fn a_different_window_with_the_same_geometry_is_stale() {
        let first =
            hypr_window(br#"{"pid":92,"address":"0xab","at":[24,117],"size":[960,900]}"#).unwrap();
        let second =
            hypr_window(br#"{"pid":92,"address":"0xac","at":[24,117],"size":[960,900]}"#).unwrap();
        assert_ne!(first, second);
    }
    #[test]
    fn monitors_are_spatially_ordered_and_share_bounds() {
        let desk = Desktop::parse(MONITORS).unwrap();
        assert_eq!(
            desk.outputs
                .iter()
                .map(|o| o.name.as_str())
                .collect::<Vec<_>>(),
            ["left", "main"]
        );
        let other = desk.on_output("left").unwrap();
        assert_eq!(
            other.pointer_position(Point { x: 540, y: 960 }).unwrap(),
            (540, 960, 3640, 1920)
        );
        assert!(desk.on_output("missing").is_err());
    }

    #[test]
    fn invalid_screen_data_is_rejected() {
        assert!(Desktop::parse(b"[]").is_err());
        assert!(Desktop::parse(br#"[{"name":"bad","x":0,"y":0,"width":1080,"height":1920,"transform":0,"scale":0,"focused":true}]"#).is_err());
    }
}
