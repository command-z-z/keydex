//! Read-only compositor metadata. Never forward complete compositor responses,
//! which can include window titles, command lines or other private data.
use crate::desktop::{self, Desktop};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::json;
use std::{env, process::Command};

pub(super) fn accepts(step: &[String]) -> bool {
    matches!(step, [name] if matches!(name.as_str(), "cursor" | "window" | "app"))
}

pub(super) fn run(name: &str) -> Result<()> {
    let result = match name {
        "app" => json!({"app_id": desktop::app_id()?}),
        "cursor" => {
            ensure!(
                env::var_os("SWAYSOCK").is_none()
                    || env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
                "cursor requires Hyprland. Sway does not expose pointer coordinates"
            );
            let out = Command::new("hyprctl")
                .args(["-j", "cursorpos"])
                .output()
                .context("cannot run hyprctl")?;
            ensure!(out.status.success(), "hyprctl cursor query failed");
            #[derive(Deserialize)]
            struct Cursor {
                x: i32,
                y: i32,
            }
            let Cursor { x, y } = serde_json::from_slice(&out.stdout)?;
            json!({"x":x, "y":y})
        }
        "window" => {
            let desk = Desktop::current()?;
            let window = desk.window()?.map(|w| {
                json!({
                    "pid":w.pid,
                    "x": desk.screen.x + w.rect.x, "y": desk.screen.y + w.rect.y,
                    "width": w.rect.w, "height": w.rect.h,
                })
            });
            json!({"window":window})
        }
        _ => unreachable!("validated inspection request"),
    };
    println!("{result}");
    Ok(())
}
