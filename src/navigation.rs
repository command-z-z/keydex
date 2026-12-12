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
        let targets = ocr_targets(words, query.is_some() || self.cli.text.is_some());
        build_session(self.cli, self.screen, Mode::Hints, targets, query).map(Some)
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
    if !force_ocr && (auto || cli.strategy == Strategy::Axtree) {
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
    if search || force_ocr || cli.strategy == Strategy::Vision {
        if !cli.dump {
            return Ok(Detection::Reading(vision::Reading::start(
                &desk.output,
                screen.w,
                screen.h,
                &cli.lang,
            )?));
        }
        let words = vision::words(&desk.output, screen.w, screen.h, &cli.lang)?;
        return Ok(Detection::Ready(
            mode,
            ocr_targets(words, search || force_ocr),
        ));
    }
    match vision::detect(&desk.output, screen.w, screen.h) {
        Ok(rects) if !auto || !rects.is_empty() => Ok(Detection::Ready(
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
        Err(error) if auto => {
            eprintln!("keydex: {error}, using grid");
            Ok(Detection::Ready(Mode::Grid, vec![]))
        }
        Err(error) => Err(error),
    }
}

fn is_han(c: char) -> bool {
    matches!(c, '㐀'..='鿿' | '豈'..='﫿' | '𠀀'..='𲎯')
}

fn ocr_targets(words: Vec<crate::vim::Word>, search: bool) -> Vec<Target> {
    // Sparse OCR often emits each Chinese character separately. Group adjacent
    // glyphs on the same line for search, never across an inter-control gap.
    let mut out: Vec<Target> = vec![];
    for word in words {
        let r = word.rect;
        if let Some(prev) = out.last_mut()
            && (search || (prev.text.ends_with(is_han) && word.text.starts_with(is_han)))
        {
            let a = prev.rect;
            let height = a.h.min(r.h);
            if r.x >= a.x
                && r.x <= a.x + a.w as i32 + (height / 2) as i32
                && a.center().y.abs_diff(r.center().y) <= height / 3
            {
                let bottom = (a.y + a.h as i32).max(r.y + r.h as i32);
                prev.rect.y = r.y.min(a.y);
                prev.rect.h = bottom.abs_diff(prev.rect.y);
                prev.rect.w = a.w.max((r.x + r.w as i32).abs_diff(a.x));
                if word.text.is_ascii() && prev.text.is_ascii() {
                    prev.text.push(' ');
                }
                prev.text.push_str(&word.text);
                continue;
            }
        }
        out.push(Target {
            rect: r,
            text: word.text,
            role: "text".into(),
        });
    }
    out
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
        let (mode, targets, pending) = match detection {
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
        let session = build_session(&cli, screen, mode, targets, cli.search.as_deref())?;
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
        match overlay::run(&desk, session, &cli, pending)? {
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

#[test]
fn split_han_glyphs_stay_searchable_after_opening_visual_hints() {
    let word = |x, text: &str| crate::vim::Word {
        rect: Rect {
            x,
            y: 4,
            w: 12,
            h: 16,
        },
        text: text.into(),
    };
    let items = ocr_targets(vec![word(0, "设"), word(13, "置"), word(60, "另")], false);
    assert_eq!(items.len(), 2);
    assert!(crate::search::matches(&items[0].text, "sz"));
    assert_eq!(items[0].rect.w, 25);
}
