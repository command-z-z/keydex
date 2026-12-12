//! Run additional modes, keeping command launches, clipboard changes and
//! pointer selections outside the keyboard grab.
use crate::{
    Cli,
    commands::Commands,
    desktop::Desktop,
    overlay::tools::{self, Effect, Monitors, Tool},
    pointer::{Action, Pointer},
    session::Rect,
    vim::{Vim, Word},
    vision,
};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    env,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

pub fn config_path() -> Result<PathBuf> {
    let root = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .context("no config directory, pass --config FILE")?;
    Ok(root.join("keydex/config.toml"))
}

fn pointer(preview: bool) -> Result<Option<Pointer>> {
    (!preview).then(Pointer::connect).transpose()
}

pub fn commands(desktop: &Desktop, commands: Commands, preview: bool) -> Result<()> {
    let mut pointer = pointer(preview)?;
    match tools::run(desktop, Tool::Commands(commands), pointer.as_mut())? {
        Some(Effect::Launch(args)) => {
            if preview {
                println!("{}", json!({"launch":args}));
            } else {
                Command::new(&args[0])
                    .args(&args[1..])
                    .stdin(Stdio::null())
                    .env_remove("KEYDEX_WORKER")
                    .env_remove("KEYDEX_MACRO_STEP")
                    .stderr(Stdio::null())
                    .stdout(Stdio::null())
                    .spawn()
                    .with_context(|| format!("start {}", args[0]))?;
            }
        }
        Some(Effect::Click(action)) => {
            if let Some(mut pointer) = pointer {
                ensure!(
                    Desktop::current()? == *desktop,
                    "output changed, click cancelled"
                );
                pointer.click(action)?;
            } else {
                println!("{}", action.label());
            }
        }
        None | Some(Effect::Finished) => {}
        _ => unreachable!("unexpected command action"),
    }
    Ok(())
}

pub fn monitor(desktop: &Desktop, cli: &Cli) -> Result<()> {
    let monitors = Monitors::new(desktop, &cli.alphabet, cli.reverse)?;
    if cli.dump {
        println!("{}", json!({"monitors":monitors.targets}));
        return Ok(());
    }
    let mut pointer = pointer(cli.dry_run)?;
    if let Some(Effect::Monitor(name)) =
        tools::run(desktop, Tool::Monitor(monitors), pointer.as_mut())?
    {
        let selected = desktop.on_output(&name)?;
        let s = selected.screen;
        if let Some(pointer) = pointer {
            ensure!(
                Desktop::current()? == *desktop,
                "display layout changed, move cancelled"
            );
            let point = Rect { x: 0, y: 0, ..s }.center();
            pointer.perform(&selected, point, Action::MoveMouse)?;
        } else {
            println!("{} {}", s.center().x, s.center().y);
        }
    }
    Ok(())
}

fn parse_words(bytes: &[u8], screen: Rect) -> Result<Vec<Word>> {
    #[derive(serde::Deserialize)]
    struct Words {
        words: Vec<Word>,
    }
    let data: Words = serde_json::from_slice(bytes)
        .context("expected a words array with text, x, y, width and height")?;
    Ok(data
        .words
        .into_iter()
        .filter_map(|mut word| {
            let r = &mut word.rect;
            r.x = r.x.checked_sub(screen.x)?;
            r.y = r.y.checked_sub(screen.y)?;
            word.rect = r.clip(screen)?;
            Some(word)
        })
        .collect())
}

pub fn vim(desktop: &Desktop, cli: &Cli) -> Result<()> {
    let s = desktop.screen;
    let window = desktop.window()?;
    let mut fixed = cli
        .targets
        .as_deref()
        .map(|raw| parse_words(&crate::read_targets(raw)?, s))
        .transpose()?;
    if cli.dump {
        let mut words = match fixed {
            Some(words) => words,
            None => {
                vision::Capture::new(desktop, window, cli.capture_scope)?
                    .read(cli)?
                    .wait()?
                    .words
            }
        };
        for word in &mut words {
            word.rect.x += s.x;
            word.rect.y += s.y;
        }
        println!("{}", json!({"words":words,"output":desktop.output}));
        return Ok(());
    }
    let check = || -> Result<()> {
        ensure!(
            Desktop::current()? == *desktop && desktop.window()? == window,
            "active window or display changed, Vim cancelled"
        );
        Ok(())
    };
    let mut history: Option<Box<Vim>> = None;
    loop {
        let mut pointer = pointer(cli.dry_run)?;
        let effect = if let Some(words) = fixed.take() {
            tools::run(
                desktop,
                Tool::Vim(Box::new(Vim::new(words)?)),
                pointer.as_mut(),
            )?
        } else {
            if history.is_some() {
                check()?;
            }
            let reading = vision::Capture::new(desktop, window, cli.capture_scope)?.read(cli)?;
            tools::live_vim(desktop, reading, cli.edit, pointer.as_mut(), &mut history)?
        };
        let reread = matches!(effect, Some(Effect::Reread(_)));
        match effect {
            Some(Effect::Reread(dy)) if dy != 0 => {
                if let Some(ptr) = pointer {
                    check()?;
                    let point = history
                        .as_ref()
                        .and_then(|v| v.view().cursor)
                        .context("no text to scroll")?
                        .center();
                    if let Some(win) = window {
                        ensure!(
                            point.x >= win.rect.x
                                && point.y >= win.rect.y
                                && point.x.abs_diff(win.rect.x) < win.rect.w
                                && point.y.abs_diff(win.rect.y) < win.rect.h,
                            "scroll target outside the active window"
                        );
                    }
                    ptr.perform(desktop, point, Action::MoveMouse)?;
                    check()?;
                    let mut wheel = Pointer::connect()?;
                    if crate::config::style().smooth_scroll {
                        wheel.scroll_smooth(0, dy)?;
                    } else {
                        wheel.scroll(0, dy)?;
                    }
                } else {
                    println!("scroll 0 {dy}");
                }
            }
            Some(Effect::Reread(_)) => {}
            Some(Effect::Edit(edit)) => {
                ensure!(cli.edit, "editing requires --edit");
                if let Some(pointer) = pointer {
                    edit.execute(
                        desktop,
                        window.context("no focused window to edit")?,
                        pointer,
                    )?;
                } else {
                    println!(
                        "{}",
                        json!({"edit":edit.change,"x":s.x+edit.at.x,"y":s.y+edit.at.y})
                    );
                }
            }
            Some(Effect::Copy(text)) => {
                if cli.dry_run {
                    println!("{text}");
                } else {
                    copy(&text)?;
                }
            }
            Some(Effect::Select(point)) => {
                if let Some(pointer) = pointer {
                    ensure!(
                        Desktop::current()? == *desktop && desktop.window()? == window,
                        "active window or display changed, click cancelled"
                    );
                    pointer.perform(desktop, point, cli.action.unwrap_or(Action::LeftClick))?;
                } else {
                    println!("{} {}", point.x + s.x, point.y + s.y);
                }
            }
            None => return Ok(()),
            _ => unreachable!("unexpected Vim action"),
        }
        if !reread && !cli.repeat {
            return Ok(());
        }
        // Let the compositor retire the overlay and the app present its
        // changed text. Re-check focus before every subsequent capture.
        std::thread::sleep(std::time::Duration::from_millis(if reread {
            180
        } else {
            140
        }));
    }
}

fn copy(text: &str) -> Result<()> {
    let mut child = Command::new("wl-copy")
        .args(["--type", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .context("start wl-copy (install wl-clipboard for Vim copy)")?;
    let write = child
        .stdin
        .take()
        .context("missing wl-copy pipe")?
        .write_all(text.as_bytes());
    let status = child.wait()?;
    ensure!(status.success(), "wl-copy exited with {status}");
    write.context("send selected text to wl-copy")
}

#[test]
fn imported_words_use_local_logical_pixels() {
    let s = Rect {
        x: -500,
        y: 32,
        w: 500,
        h: 400,
    };
    let words=parse_words(br#"{"words":[{"text":"ok","x":-460,"y":42,"width":83,"height":30},{"text":"skip","x":88,"y":0,"width":30,"height":40}]}"#,s).unwrap();
    assert_eq!(words.len(), 1);
    assert_eq!(
        words[0].rect,
        Rect {
            x: 40,
            y: 10,
            w: 83,
            h: 30
        }
    );
}
