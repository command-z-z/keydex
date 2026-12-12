//! Logical pixels throughout. Cairo scales the final image for wl_surface.
use std::{collections::HashMap, f64::consts::FRAC_PI_2};

use anyhow::{Context as _, Result};
use cairo::{Context, FontSlant, FontWeight, Format, ImageSurface};

use crate::session::{Rect, View};

/// Keep collision offsets while filtering hints. Otherwise removing one
/// label might move its neighbor just as the user is typing it.
#[derive(Default)]
pub(super) struct Layout {
    positions: HashMap<String, Bounds>,
}

#[derive(Clone, Copy)]
struct Bounds {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Bounds {
    fn intersects(self, b: Self) -> bool {
        self.x < b.x + b.w + 2.0
            && self.x + self.w + 2.0 > b.x
            && self.y < b.y + b.h + 2.0
            && self.y + self.h + 2.0 > b.y
    }

    fn path(self, cr: &Context) {
        // show_text leaves a current point. Without a fresh path Cairo
        // would join it to the start of the next chip's first arc.
        cr.new_path();
        let (x, y, r, b) = (self.x, self.y, self.x + self.w, self.y + self.h);
        for (q, (cx, cy)) in [
            (r - 5., b - 5.),
            (x + 5., b - 5.),
            (x + 5., y + 5.),
            (r - 5., y + 5.),
        ]
        .into_iter()
        .enumerate()
        {
            let start = q as f64 * FRAC_PI_2;
            cr.arc(cx, cy, 5., start, start + FRAC_PI_2);
        }
        cr.close_path();
    }
}

fn center(rect: Rect) -> (f64, f64) {
    let point = rect.center();
    (point.x.into(), point.y.into())
}

// Keep chips on screen. Try the nearest free slot when adjacent controls
// are smaller than their labels. Never change the target's actual bounds.
fn place(target: Rect, width: f64, screen: (f64, f64), used: &[Bounds]) -> Bounds {
    let (cx, cy) = center(target);
    let xmax = (screen.0 - width - 1.).max(1.);
    let height = crate::config::style().font_size + 8.;
    let ymax = (screen.1 - height - 1.).max(1.);
    // Clamp before moving so there is room for a full chip near an edge.
    let left = (cx - width / 2.).round().clamp(1., xmax);
    let top = (cy - height / 2.).clamp(1., ymax);
    let at = |i: f64, j: f64| Bounds {
        x: (left + i * (width + 4.)).clamp(1., xmax),
        y: (top + j * (height + 4.)).clamp(1., ymax),
        w: width,
        h: height,
    };
    [
        (0., 0.),
        (0., -1.),
        (0., 1.),
        (-1., 0.),
        (1., 0.),
        (-1., -1.),
        (1., -1.),
        (-1., 1.),
        (1., 1.),
    ]
    .into_iter()
    .map(|(dx, dy)| at(dx, dy))
    .find(|b| !used.iter().any(|u| u.intersects(*b)))
    .unwrap_or_else(|| at(0., 0.))
}

pub(super) fn render(
    size: (u32, u32),
    scale: i32,
    view: &View,
    layout: &mut Layout,
) -> Result<ImageSurface> {
    let pixels = |n| {
        i32::try_from(n)
            .ok()
            .and_then(|v| v.checked_mul(scale))
            .context("output too large")
    };
    let image = ImageSurface::create(Format::ARgb32, pixels(size.0)?, pixels(size.1)?)?;
    image.set_device_scale(scale.into(), scale.into());
    let cr = Context::new(&image)?;
    let screen = (f64::from(size.0), f64::from(size.1));
    if let Some(region) = view.region {
        draw_region(&cr, region, view)?;
    }

    for rect in &view.highlights {
        cr.rectangle(rect.x.into(), rect.y.into(), rect.w.into(), rect.h.into());
    }
    cr.set_source_rgba(0.06, 0.65, 0.96, 0.38);
    cr.fill()?;
    if let Some(r) = view.cursor {
        cr.rectangle(r.x.into(), r.y.into(), r.w.into(), r.h.into());
        cr.set_source_rgba(1., 0.76, 0.12, 0.43);
        cr.fill_preserve()?;
        cr.set_line_width(3.);
        cr.set_source_rgb(0.06, 0.09, 0.16);
        cr.stroke_preserve()?;
        cr.set_source_rgb(1., 0.85, 0.15);
        cr.set_line_width(1.5);
        cr.stroke()?;
    }

    let style = crate::config::style();
    let ink = |c: crate::config::Color| cr.set_source_rgb(c.0, c.1, c.2);
    cr.select_font_face(&style.font_family, FontSlant::Normal, FontWeight::Bold);
    cr.set_font_size(style.font_size);
    let advance = cr.text_extents("M")?.x_advance();
    if view.badges.first().is_none_or(|badge| badge.typed == 0) {
        layout.positions.clear();
    }
    let mut chips = Vec::with_capacity(view.badges.len());
    for badge in &view.badges {
        let width = badge.label.len() as f64 * advance + 12.;
        // Put labels on the leading edge of wide controls. The actual click
        // stays centered and grid cells always show a centered badge.
        let mut anchor = badge.rect;
        if view.region.is_none() && f64::from(anchor.w) > 2. * width + 24. {
            anchor.w = width.ceil() as u32 + 8;
        }
        let b = *layout
            .positions
            .entry(badge.label.clone())
            .or_insert_with(|| place(anchor, width, screen, &chips));
        chips.push(b);
        let (x, y) = center(anchor);
        if x < b.x || x > b.x + b.w || y < b.y || y > b.y + b.h {
            cr.move_to(x, y);
            cr.line_to(b.x + b.w / 2., b.y + b.h / 2.);
            cr.set_line_width(3.);
            cr.set_source_rgb(0.05, 0.09, 0.14);
            cr.stroke_preserve()?;
            cr.set_line_width(1.5);
            ink(style.background);
            cr.stroke()?;
        }
    }
    for (badge, b) in view.badges.iter().zip(&chips) {
        b.path(&cr);
        if badge.typed > 0 || view.cursor == Some(badge.rect) {
            ink(style.accent);
        } else {
            ink(style.background);
        }
        cr.fill_preserve()?;
        cr.set_source_rgb(0.05, 0.09, 0.14);
        cr.set_line_width(1.5);
        cr.stroke()?;
        cr.move_to(b.x + 6., b.y + b.h / 2. + style.font_size * 0.375);
        let (typed, rest) = badge.label.split_at(badge.typed);
        cr.set_source_rgb(0.22, 0.48, 0.46);
        cr.show_text(typed)?;
        ink(style.foreground);
        cr.show_text(rest)?;
    }

    cr.set_font_size(13.);
    let mut width = cr.text_extents(&view.status)?.x_advance() + 24.;
    if width > screen.0 {
        cr.set_font_size((13. * (screen.0 - 32.) / (width - 24.)).max(8.));
        width = cr.text_extents(&view.status)?.x_advance() + 24.;
    }
    // On a 720p 9x9 grid the first and last rows cover both usual locations.
    // Prefer an edge, then use a clear band between adjacent rows.
    let mut status = (0..=size.1.saturating_sub(44) / 2)
        .step_by(4)
        .flat_map(|d| [screen.1 - 44. - f64::from(d), 12. + f64::from(d)])
        .map(|y| Bounds {
            x: ((screen.0 - width) / 2.).round(),
            y,
            w: width,
            h: 32.,
        });
    if let Some(r) = view.cursor {
        chips.push(Bounds {
            x: r.x.into(),
            y: r.y.into(),
            w: r.w.into(),
            h: r.h.into(),
        });
    }
    // Avoid obscuring the selection point in bisect mode.
    if let Some(region) = view.region {
        let (x, y) = center(region);
        chips.push(Bounds {
            x: x - 11.,
            y: y - 11.,
            w: 22.,
            h: 22.,
        });
    }
    if let Some(b) = status.find(|b| !chips.iter().any(|chip| chip.intersects(*b))) {
        b.path(&cr);
        cr.set_source_rgba(0.04, 0.08, 0.13, 0.95);
        cr.fill_preserve()?;
        cr.set_line_width(1.);
        cr.set_source_rgb(0.5, 0.95, 0.87);
        cr.stroke()?;
        cr.move_to(b.x + 12., b.y + 21.);
        cr.show_text(&view.status)?;
    }
    Ok(image)
}

fn draw_region(cr: &Context, rect: Rect, view: &View) -> Result<()> {
    // The selected region stays transparent. Show the exact point Enter
    // would choose even if the remaining region is only one pixel wide.
    cr.set_source_rgba(0.03, 0.06, 0.11, 0.34);
    cr.paint()?;
    cr.rectangle(rect.x.into(), rect.y.into(), rect.w.into(), rect.h.into());
    cr.set_operator(cairo::Operator::Clear);
    cr.fill_preserve()?;
    cr.set_operator(cairo::Operator::Over);
    cr.set_source_rgb(0.04, 0.87, 0.76);
    cr.set_line_width(2.);
    cr.stroke()?;
    for cell in &view.badges {
        let r = cell.rect;
        cr.rectangle(r.x.into(), r.y.into(), r.w.into(), r.h.into());
    }
    cr.set_source_rgba(0.09, 0.14, 0.22, 0.45);
    cr.set_line_width(2.);
    cr.stroke_preserve()?;
    cr.set_source_rgba(1., 1., 1., 0.75);
    cr.set_line_width(1.);
    cr.stroke()?;
    let (x, y) = center(rect);
    cr.move_to(x - 11., y);
    cr.line_to(x + 11., y);
    cr.move_to(x, y - 11.);
    cr.line_to(x, y + 11.);
    cr.set_source_rgb(0.03, 0.06, 0.11);
    cr.set_line_width(4.);
    cr.stroke_preserve()?;
    cr.set_source_rgb(1., 0.48, 0.26);
    cr.set_line_width(2.);
    cr.stroke()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Badge;

    #[test]
    fn grid_displays_status_even_when_first_and_last_rows_occupy_the_edges() {
        use crate::session::{Mode, Session};
        let session = Session::new(Mode::Grid, 1280, 720, vec![], "asdfghjkl", false).unwrap();
        let mut view = session.view();
        let mut layout = Layout::default();
        let preview = render((1280, 720), 1, &view, &mut layout).unwrap();
        view.status = "PREVIEW    Confirm selection".into();
        let confirmed = render((1280, 720), 1, &view, &mut layout).unwrap();
        preview
            .with_data(|p| {
                confirmed
                    .with_data(|q| {
                        assert!(p != q, "action status was entirely hidden by grid labels");
                    })
                    .unwrap()
            })
            .unwrap();
    }

    #[test]
    fn vim_cursor_and_selection_leave_the_rest_transparent() {
        let view = View {
            cursor: Some(Rect {
                x: 50,
                y: 60,
                w: 8,
                h: 18,
            }),
            highlights: vec![Rect {
                x: 60,
                y: 60,
                w: 36,
                h: 18,
            }],
            ..View::default()
        };
        let image = render((300, 180), 1, &view, &mut Layout::default()).unwrap();
        image
            .with_data(|data| {
                let alpha = |x: usize| data[4 * (300 * 65 + x) + 3];
                assert!(alpha(54) > 0 && alpha(80) > 0);
                assert_eq!(alpha(125), 0);
            })
            .unwrap();
    }

    #[test]
    fn neighboring_chips_fit_near_screen_edge() {
        let rect = Rect {
            x: 395,
            y: 195,
            w: 4,
            h: 4,
        };
        let screen = (400., 200.);
        let first = place(rect, 30., screen, &[]);
        let second = place(rect, 30., screen, &[first]);
        assert!(first.x + first.w < screen.0);
        assert!(first.y + first.h < screen.1);
        assert!(!first.intersects(second));
    }

    #[test]
    fn filtering_hints_does_not_move_previously_displaced_labels() {
        let badge = |x, code: &str| Badge {
            rect: Rect {
                x,
                y: 60,
                w: 10,
                h: 10,
            },
            label: code.to_owned(),
            typed: 0,
        };
        let mut view = View {
            badges: vec![badge(10, "A"), badge(21, "SS")],
            status: "Hints".into(),
            region: None,
            ..View::default()
        };
        let mut layout = Layout::default();
        render((160, 120), 1, &view, &mut layout).unwrap();
        let previous = layout.positions["SS"].y;
        assert_ne!(previous, layout.positions["A"].y);
        view.badges.remove(0);
        view.badges[0].typed = 1;
        render((160, 120), 1, &view, &mut layout).unwrap();
        assert_eq!(layout.positions["SS"].y, previous);
    }

    #[test]
    fn bottom_selection_stays_visible_in_bisect_mode() {
        let view = View {
            region: Some(Rect {
                x: 60,
                y: 70,
                w: 40,
                h: 40,
            }),
            status: "BISECT".into(),
            badges: vec![],
            ..View::default()
        };
        let image = render((160, 120), 1, &view, &mut Layout::default()).unwrap();
        image
            .with_data(|bytes| {
                // The center of the crosshair should be bright orange. The
                // surrounding area should be transparent, not covered by text.
                let pixel = |x: usize| {
                    let offset = (90 * 160 + x) * 4;
                    u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap())
                };
                assert_eq!(pixel(80) >> 16, 0xffff);
                assert_eq!(pixel(94), 0);
            })
            .unwrap();
    }

    #[test]
    fn empty_space_between_labels_and_footer_is_transparent() {
        let view = View {
            region: None,
            status: "Hints".into(),
            badges: vec![Badge {
                rect: Rect {
                    x: 40,
                    y: 10,
                    w: 120,
                    h: 36,
                },
                label: "A".into(),
                typed: 0,
            }],
            ..View::default()
        };
        let mut layout = Layout::default();
        let image = render((400, 300), 1, &view, &mut layout).unwrap();
        image
            .with_data(|bytes| {
                assert!(bytes[400 * 4 * 80..400 * 4 * 210].iter().all(|p| *p == 0));
            })
            .unwrap();
        let chip = layout.positions["A"];
        assert!(
            chip.x + chip.w < 100.,
            "the button caption should remain visible"
        );
    }

    #[test]
    fn scaled_layer_only_paints_over_the_target_and_status() {
        let view = View {
            region: None,
            status: "Hints".into(),
            badges: vec![Badge {
                rect: Rect {
                    x: 50,
                    y: 20,
                    w: 40,
                    h: 30,
                },
                label: "az".into(),
                typed: 1,
            }],
            ..View::default()
        };
        let image = render((160, 120), 2, &view, &mut Layout::default()).unwrap();
        assert_eq!((image.width(), image.height()), (320, 240));
        image
            .with_data(|bytes| {
                assert_eq!(&bytes[..4], &[0; 4]);
                let center = (70 * 320 + 140) * 4;
                assert_ne!(&bytes[center..center + 4], &[0; 4]);
            })
            .unwrap();
    }
}
