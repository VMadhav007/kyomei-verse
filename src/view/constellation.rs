use super::*;
use crate::timeline::{CONSTELLATION_SIZE, StarCue};

pub(crate) const STAR_MS: u64 = 180;
const WHITE: u32 = 0xfffaf4;

// Coordinates are relative to the lyric stage. Each new star links to its
// predecessor and, where indicated, one earlier star to close a triangle.
const MAP: [(f64, f64, Option<usize>); CONSTELLATION_SIZE] = [
    (0.45, 0.46, None),
    (0.36, 0.68, None),
    (0.61, 0.52, None),
    (0.49, 0.30, Some(0)),
    (0.73, 0.36, Some(2)),
    (0.83, 0.64, Some(2)),
    (0.65, 0.69, Some(2)),
    (0.48, 0.58, Some(1)),
    (0.34, 0.35, Some(0)),
    (0.24, 0.52, Some(1)),
    (0.29, 0.70, Some(7)),
    (0.14, 0.67, Some(9)),
    (0.15, 0.47, Some(8)),
    (0.23, 0.29, Some(8)),
    (0.21, 0.71, Some(11)),
    (0.43, 0.72, Some(7)),
    (0.62, 0.26, Some(3)),
    (0.88, 0.45, Some(4)),
    (0.74, 0.71, Some(5)),
    (0.78, 0.25, Some(16)),
];

fn point(area: Rect, i: usize) -> (f64, f64) {
    let (x, y, _) = MAP[i];
    (area.x + x * area.w, area.y + y * area.h)
}

fn ease(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn page(cues: &[StarCue]) -> &[StarCue] {
    match cues.last() {
        Some(last) => &cues[cues.len() - 1 - last.slot..],
        None => cues,
    }
}

impl Renderer {
    pub(super) fn constellation(
        &mut self,
        c: &Canvas,
        timeline: &Timeline,
        f: &Frame<'_>,
        area: Rect,
        trail: bool,
    ) {
        let cues = timeline.stars();
        let seen = &cues[..cues.partition_point(|s| s.at <= f.position)];
        let current = page(seen);
        let Some(first) = current.first() else { return };
        let previous = &seen[..seen.len() - current.len()];
        let fade = if f.reduced || previous.is_empty() {
            1.
        } else {
            ease((f.position - first.at) as f64 / STAR_MS as f64)
        };
        if !trail && fade < 1. {
            self.star_field(
                c,
                timeline,
                area,
                page(previous),
                StarFrame {
                    position: f.position,
                    opacity: 1. - fade,
                    reduced: true,
                    layer: None,
                },
            );
        }
        // Cache only fully settled stars. Keep a whole page on the moving
        // layer during crossfade until a cue refreshes the static layer.
        let stable =
            f.reduced || previous.is_empty() || current.last().unwrap().at - first.at >= STAR_MS;
        if stable || !trail {
            self.star_field(
                c,
                timeline,
                area,
                current,
                StarFrame {
                    position: f.position,
                    opacity: fade,
                    reduced: f.reduced,
                    layer: stable.then_some(trail),
                },
            );
        }
    }

    fn star_field(
        &mut self,
        c: &Canvas,
        timeline: &Timeline,
        area: Rect,
        cues: &[StarCue],
        frame: StarFrame,
    ) {
        let unit = (area.w / 1000.).min(area.h / 540.);
        let newest = cues.last().unwrap().at;
        let phase = |at| {
            if frame.reduced {
                1.
            } else {
                ((frame.position - at) as f64 / STAR_MS as f64).min(1.)
            }
        };
        for (i, cue) in cues.iter().enumerate().skip(1) {
            let settled = frame.reduced || newest - cue.at >= STAR_MS;
            if frame.layer.is_some_and(|trail| trail != settled) {
                continue;
            }
            let to = point(area, i);
            let t = phase(cue.at);
            let travel = ease((t - 0.10) / 0.82);
            for j in [Some(i - 1), MAP[i].2].into_iter().flatten() {
                let from = point(area, j);
                let along = |p: f64| (from.0 + (to.0 - from.0) * p, from.1 + (to.1 - from.1) * p);
                c.path(
                    &[from, along(travel)],
                    (1.45 * unit).max(0.8),
                    rgba(WHITE, 0.84 * frame.opacity),
                );
                if travel > 0. && travel < 1. && j == i - 1 {
                    for k in 0..3 {
                        let p = travel - k as f64 * 0.12;
                        if p <= 0. {
                            break;
                        }
                        let (x, y) = along(p);
                        spark(
                            c,
                            x,
                            y,
                            unit * (4.8 - k as f64),
                            WHITE,
                            frame.opacity * (1. - k as f64 * 0.29),
                            t * TAU,
                        );
                    }
                }
            }
        }
        for (i, cue) in cues.iter().enumerate() {
            let next = cues.get(i + 1);
            let settled = next.is_some_and(|n| frame.reduced || newest - n.at >= STAR_MS);
            if frame.layer.is_some_and(|trail| trail != settled) {
                continue;
            }
            let (x, y) = point(area, i);
            let t = phase(cue.at);
            let hold = next.map_or(1., |n| 1. - ease(phase(n.at) * 1.22));
            let appear = ease(t * 2.1);
            let alpha = frame.opacity * appear;
            let radius = 31. * unit;
            if hold > 0. && t > 0. {
                let ring = radius * (0.32 + 0.68 * ease(t * 1.15));
                let glow = hold * frame.opacity;
                c.source(rgba(WHITE, glow * (0.35 + 0.55 * appear)));
                unsafe {
                    cairo_new_sub_path(c.0);
                    cairo_arc(c.0, x, y, ring, 0., TAU);
                    cairo_set_line_width(c.0, (1.6 * unit).max(0.85));
                    cairo_stroke(c.0);
                }
                let flare = (1. - t).powi(2);
                let reach = radius * (1.37 + 2.25 * flare);
                for (dx, dy) in [(reach, 0.), (0., reach)] {
                    c.path(
                        &[(x - dx, y - dy), (x + dx, y + dy)],
                        unit.max(0.7),
                        rgba(WHITE, glow * (0.54 + 0.4 * flare)),
                    );
                }
                c.radial(
                    x,
                    y,
                    radius,
                    &[
                        (0., rgba(WHITE, 0.50 * glow * appear)),
                        (1., rgba(WHITE, 0.)),
                    ],
                );
                unsafe {
                    cairo_new_sub_path(c.0);
                    cairo_arc(c.0, x, y, radius, 0., TAU);
                    cairo_fill(c.0);
                }
            }
            spark(
                c,
                x,
                y,
                unit * (3.8 + 6.8 * hold),
                WHITE,
                alpha,
                (1. - appear) * TAU / 8.,
            );
            let line = &timeline.lines[cue.line];
            let word = &line.constellation_beats()[cue.word];
            let duration = word.end.saturating_sub(cue.at);
            let sustained = ease((duration as f64 - 570.) / 720.);
            let small = (13. + sustained * 12.) * unit;
            let large = (38. + sustained * 55.) * unit;
            let size = small + (large - small) * hold;
            let face = if self.lyric_font == LyricFont::Default {
                8
            } else {
                4
            };
            let style = Type::new(face, 80, rgba(WHITE, alpha)).wrap(1200., 1);
            let layout = self.layout(&line.text[word.bytes.clone()], style);
            let scale = (size / 80.)
                .min(area.w * (0.092 + (0.41 - 0.092) * hold) / f64::from(layout.w.max(1)));
            let half = f64::from(layout.w) * scale / 2.;
            let x = x.clamp(area.x + half, area.right() - half);
            let y = (y + unit * (5. + 25. * hold + 14. * (1. - appear)))
                .min(area.bottom() - f64::from(layout.h) * scale);
            c.saved(|| unsafe {
                cairo_translate(c.0, x, y);
                cairo_scale(c.0, scale, scale);
                let w = f64::from(layout.w);
                let h = f64::from(layout.h);
                if hold > 0. {
                    let width = (w / 2.).ceil() as i32 + 24;
                    let height = (h / 2.).ceil() as i32 + 24;
                    if layout.word_mask.is_none() {
                        let mask = Surface::image(width, height);
                        mask.draw(|m| {
                            cairo_translate(m.0, 12., 12.);
                            cairo_scale(m.0, 0.5, 0.5);
                            layout.text(m, 0., 0., rgb(WHITE));
                        });
                        mask.blur(width as usize, height as usize);
                        mask.blur(width as usize, height as usize);
                        layout.word_mask = Some(mask);
                    }
                    c.saved(|| {
                        cairo_translate(c.0, -w / 2. - 24., -24.);
                        cairo_scale(c.0, 2., 2.);
                        c.source(rgba(WHITE, 0.72 * alpha * hold));
                        cairo_mask_surface(c.0, layout.word_mask.as_ref().unwrap().0, 0., 0.);
                    });
                }
                layout.kinetic(c, -w / 2., 0., style.color);
            });
        }
    }
}

struct StarFrame {
    position: u64,
    opacity: f64,
    reduced: bool,
    layer: Option<bool>,
}

/// Curved four-point sparkle (an astroid, so the sides pinch inward), a smaller
/// diagonal sparkle behind it, and a bright round core.
fn spark(c: &Canvas, x: f64, y: f64, size: f64, accent: u32, alpha: f64, turn: f64) {
    const N: usize = 40;
    let star = |radius: f64, rotation: f64| {
        std::array::from_fn::<_, N, _>(|i| {
            let t = i as f64 * TAU / N as f64;
            let (px, py) = (radius * t.cos().powi(5), radius * t.sin().powi(5));
            let (s, k) = (rotation.sin(), rotation.cos());
            (x + px * k - py * s, y + px * s + py * k)
        })
    };
    c.path(&star(size * 2.6, turn), 0., rgba(accent, alpha));
    c.path(
        &star(size * 1.2, turn + TAU / 8.),
        0.,
        rgba(accent, alpha * 0.55),
    );
    let core = std::array::from_fn::<_, 14, _>(|i| {
        let t = i as f64 * TAU / 14.;
        (x + size * 0.2 * t.cos(), y + size * 0.2 * t.sin())
    });
    c.path(&core, 0., rgba(accent, (alpha * 1.4).min(1.)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_resets_on_capacity_and_silence() {
        use crate::timeline::Line;
        let tl = Timeline::new(
            vec![
                Line::new(0, 4200, "word ".repeat(21), vec![]),
                Line::new(6500, 7000, "again".into(), vec![]),
            ],
            7000,
        );
        let stars = tl.stars();
        assert_eq!(page(&stars[..20]).len(), 20);
        assert_eq!(page(&stars[..21]).len(), 1);
        assert_eq!(page(stars).len(), 1);
        assert_eq!(page(&stars[..3]).len(), 3);
    }

    #[test]
    fn timed_phrases_split_once_and_preserve_original_cues() {
        let line = crate::timeline::Line::new(
            0,
            2000,
            "Lève les yeux".into(),
            vec![(0, 1000, "Lève les".into()), (900, 2000, "yeux".into())],
        );
        let beats = line.constellation_beats();
        assert_eq!(
            beats
                .iter()
                .map(|b| (b.at, &line.text[b.bytes.clone()]))
                .collect::<Vec<_>>(),
            [(0, "Lève"), (450, "les"), (900, "yeux")]
        );
        assert!(std::ptr::eq(beats, line.constellation_beats()));
        assert_eq!(line.beats().len(), 2);
    }
}
