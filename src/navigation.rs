//! One capture per choice. The overlay is gone before the next capture,
//! preventing labels from becoming targets in the next scan.
use crate::{
    Cli, CommandName, Strategy, accessible,
    desktop::{Desktop, Window},
    overlay::{self, Choice},
    pointer::Pointer,
    session::{Mode, Rect, Session, Target},
    vision,
};
use anyhow::{Result, ensure};
use serde_json::json;
use std::time::Duration;

fn any_visible(targets: &[Target], screen: Rect) -> bool {
    targets.iter().any(|t| t.rect.clip(screen).is_some())
}

enum Detection {
    Ready(Mode, Vec<Target>),
    Reading(vision::Reading),
}

pub struct Pending<'a> {
    cli: &'a Cli,
    screen: Rect,
    reading: vision::Reading,
}

impl Pending<'_> {
    pub fn poll(&mut self, query: Option<&str>) -> Result<Option<Session>> {
        let Some(words) = self.reading.poll()? else {
            return Ok(None);
        };
        ocr_session(self.cli, self.screen, words, query).map(Some)
    }
}

fn detect(cli: &Cli, desk: &Desktop, window: Option<Window>, force_ocr: bool) -> Result<Detection> {
    let mode = match cli.mode {
        CommandName::Hints => Mode::Hints,
        CommandName::Grid => Mode::Grid,
        CommandName::RecursiveGrid => Mode::RecursiveGrid,
        CommandName::Bisect => Mode::Bisect,
        _ => unreachable!("not a navigation mode"),
    };
    if mode != Mode::Hints {
        return Ok(Detection::Ready(mode, Vec::new()));
    }
    let screen = desk.screen;
    let search = cli.search.is_some() || cli.text.is_some();
    let auto = cli.strategy == Strategy::Auto;
    let role = cli.role.as_deref().map(str::to_ascii_lowercase);
    let visual = matches!(role.as_deref(), Some("text" | "contour"));
    if !force_ocr && ((auto && !visual) || cli.strategy == Strategy::Axtree) {
        match accessible(window, Duration::from_millis(if auto { 450 } else { 2000 })) {
            Ok(targets)
                if !auto
                    || (any_visible(&targets, screen)
                        && (!search || targets.iter().any(|t| !t.text.is_empty()))) =>
            {
                return Ok(Detection::Ready(mode, targets));
            }
            Ok(_) => {}
            Err(error) if auto => eprintln!("keydex: {error}, trying screen detection"),
            Err(error) => return Err(error),
        }
    }
    if cli.role.is_some() && auto && !force_ocr && !visual {
        // A grid point has no semantic role. Falling back to a grid here
        // would turn an empty "button" query into 81 clickable candidates.
        return Ok(Detection::Ready(mode, vec![]));
    }
    let capture = vision::Capture::new(desk, window, cli.capture_scope)?;
    if (search && role.as_deref() != Some("contour"))
        || force_ocr
        || matches!(cli.strategy, Strategy::Vision | Strategy::Segment)
        || role.as_deref() == Some("text")
    {
        return Ok(Detection::Reading(capture.read(cli)?));
    }
    match capture.detect() {
        Ok(rects) if !auto || cli.role.is_some() || !rects.is_empty() => Ok(Detection::Ready(
            mode,
            rects
                .into_iter()
                .map(|rect| Target {
                    rect,
                    text: String::new(),
                    role: "contour".into(),
                })
                .collect(),
        )),
        Ok(_) => Ok(Detection::Ready(Mode::Grid, vec![])),
        Err(error) if auto && cli.role.is_none() => {
            eprintln!("keydex: {error}, using grid");
            Ok(Detection::Ready(Mode::Grid, vec![]))
        }
        Err(error) => Err(error),
    }
}

fn ocr_session(
    cli: &Cli,
    screen: Rect,
    scan: vision::Scan,
    query: Option<&str>,
) -> Result<Session> {
    let targets = scan
        .words
        .into_iter()
        .map(|word| Target {
            rect: word.rect,
            text: word.text,
            role: "text".into(),
        })
        .chain(scan.shapes.into_iter().map(|rect| Target {
            rect,
            text: String::new(),
            role: "contour".into(),
        }))
        .collect();
    let mut session = build_session(cli, screen, Mode::Hints, targets, None)?;
    session.set_ocr_glyphs(scan.han, cli.text.as_deref());
    if let Some(query) = query {
        session.start_search(query.to_owned());
    }
    Ok(session)
}

fn build_session(
    cli: &Cli,
    screen: Rect,
    mode: Mode,
    mut targets: Vec<Target>,
    query: Option<&str>,
) -> Result<Session> {
    targets.retain(|t| {
        cli.role
            .as_deref()
            .is_none_or(|r| r.eq_ignore_ascii_case(&t.role))
            && cli
                .text
                .as_deref()
                .is_none_or(|q| crate::search::matches(&t.text, q))
    });
    let mut session = Session::new(
        mode,
        screen.w,
        screen.h,
        targets.iter().map(|t| t.rect).collect(),
        &cli.alphabet,
        cli.reverse,
    )?;
    session.describe(targets);
    if let Some(query) = query {
        session.start_search(query.to_owned());
    }
    Ok(session)
}

pub fn run(mut desk: Desktop, mut cli: Cli) -> Result<()> {
    let fixed = cli
        .targets
        .as_deref()
        .map(crate::read_targets)
        .transpose()?;
    let mut options = overlay::SelectionOptions::new(cli.precise);
    let mut ocr = false;
    loop {
        let screen = desk.screen;
        let window = if cli.mode == CommandName::Hints {
            desk.window()?
        } else {
            None
        };
        let detection = match &fixed {
            Some(bytes) => Detection::Ready(Mode::Hints, desk.targets(bytes)?),
            None => detect(&cli, &desk, window, ocr)?,
        };
        let (mode, targets, mut pending) = match detection {
            Detection::Ready(mode, targets) => (mode, targets, None),
            Detection::Reading(reading) => (
                Mode::Hints,
                vec![],
                Some(Pending {
                    cli: &cli,
                    screen,
                    reading,
                }),
            ),
        };
        let session = if let Some(pending) = pending.take_if(|_| cli.dump) {
            ocr_session(&cli, screen, pending.reading.wait()?, cli.search.as_deref())?
        } else {
            build_session(&cli, screen, mode, targets, cli.search.as_deref())?
        };
        if cli.dump {
            let hints:Vec<_>=session.view().badges.into_iter().map(|b|{
                let r=b.rect;
                let (title,role)=session.description(&b.label);
                json!({"label":b.label,"title":title,"role":role,"x":r.x+screen.x,"y":r.y+screen.y,"width":r.w,"height":r.h})
            }).collect();
            println!(
                "{}",
                json!({"hints":hints,"output":desk.output,"mode":mode})
            );
            return Ok(());
        }
        ensure!(
            pending.is_some()
                || mode != Mode::Hints
                || cli.search.is_some()
                || !session.view().badges.is_empty(),
            "no matching targets, try keydex grid"
        );
        let pointer = (!cli.dry_run).then(Pointer::connect).transpose()?;
        match overlay::run(&desk, session, &cli, &mut options, pending)? {
            None => return Ok(()),
            Some(Choice::Refresh { search, ocr: force }) => {
                cli.search = search;
                ocr |= force;
                // Let the compositor retire the old layer before grim captures.
                std::thread::sleep(Duration::from_millis(35));
            }
            Some(Choice::Pick {
                point,
                action,
                from,
            }) => {
                if let Some(mut pointer) = pointer {
                    ensure!(
                        Desktop::current()? == desk,
                        "display changed during selection, cancelled"
                    );
                    if mode == Mode::Hints {
                        ensure!(
                            desk.window()? == window,
                            "active window changed during selection, cancelled"
                        );
                    }
                    if let Some(start) = from {
                        let duration = if cli.smooth_ms == 0 {
                            180
                        } else {
                            cli.smooth_ms
                        };
                        pointer.drag(&desk, start, point, action, duration)?;
                    } else {
                        pointer.perform_smooth(&desk, point, action, cli.smooth_ms)?;
                    }
                } else if let Some(start) = from {
                    println!(
                        "{} {} {} {}",
                        start.x + screen.x,
                        start.y + screen.y,
                        point.x + screen.x,
                        point.y + screen.y
                    );
                } else {
                    println!("{} {}", point.x + screen.x, point.y + screen.y);
                }
                if !cli.repeat {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        desk = Desktop::current()?;
    }
}

#[test]
fn offscreen_hints_do_not_block_auto_fallback() {
    let screen = Rect {
        x: 1400,
        y: 0,
        w: 1024,
        h: 768,
    };
    let mut t = Target {
        rect: Rect {
            x: -100,
            y: 0,
            w: 20,
            h: 16,
        },
        text: String::new(),
        role: String::new(),
    };
    assert!(!any_visible(std::slice::from_ref(&t), screen));
    t.rect.x = -10;
    assert!(any_visible(&[t], screen));
}
