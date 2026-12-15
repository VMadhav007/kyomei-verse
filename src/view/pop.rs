use super::*;
use crate::timeline::Word;

pub(super) const BLUE: Color = rgb(0x100ee8);
const LIME: u32 = 0xc3ff30;
const CYAN: u32 = 0x30edff;
const PINK: u32 = 0xff409c;

// The scheduler and the renderer share these windows so a held word
// costs no animation ticks between the entrance and the final fade.
pub(crate) fn pop_windows(beats: &[Word], index: usize, end: u64) -> (u64, u64) {
    let at = beats[index].at;
    let next = beats.get(index + 1).map_or(end, |b| b.at);
    let span = next.saturating_sub(at);
    let enter = if span < 100 { 0 } else { span.min(180) * 2 / 3 };
    let fade = if index + 1 == beats.len() && span >= 360 {
        (span / 4).min(240)
    } else {
        0
    };
    (enter, end.saturating_sub(fade))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Treatment {
    Jumbo,
    Inset,
    Stack,
    Phrase,
    Multiline,
}

fn composition(line: usize, beats: &[Word], count: usize, end: u64) -> (Treatment, usize) {
    let last = count - 1;
    let onset = beats[last].at;
    let first = beats[..count].partition_point(|b| b.at < onset);
    if beats.len() == 2 && beats[0].at != beats[1].at {
        return (Treatment::Stack, 0);
    }
    // Quick connecting words belong to the same phrase, even when the
    // final word is held. Choose one composition for the whole line.
    let solo = beats.len() == 1
        || (line.is_multiple_of(4)
            && beats.len() <= 5
            && beats.windows(2).all(|pair| pair[1].at - pair[0].at >= 100));
    if solo {
        let held = count == beats.len() && end.saturating_sub(onset) >= 850;
        return (
            if held {
                Treatment::Inset
            } else {
                Treatment::Jumbo
            },
            first,
        );
    }
    // Roll longer passages in short groups. Never split a shared timestamp.
    let mut start = first / 6 * 6;
    if start > 0 && beats[start].at == beats[start - 1].at {
        let shared = beats[start].at;
        start = beats.partition_point(|beat| beat.at <= shared);
    }
    if beats.len() == start + 2 && start > 0 && beats[start].at != beats[start + 1].at {
        return (Treatment::Stack, start);
    }
    (Treatment::Phrase, start)
}

// Distance remaining, with no overshoot or rebound.
fn slide_remaining(elapsed: u64, duration: u64, reduced: bool) -> f64 {
    if reduced || elapsed >= duration {
        return 0.;
    }
    (1. - elapsed as f64 / duration as f64).powi(2)
}

fn run_scales(prefix: f64, advance: f64, natural: f64, limit: f64, slide: f64) -> (f64, f64) {
    let spread = 1. - 0.51 * slide;
    let occupied = prefix + (advance - prefix) * spread;
    let scale = natural.min(limit / occupied);
    (scale, scale * spread)
}

impl Renderer {
    pub(super) fn pop(&mut self, c: &Canvas, area: Rect, f: &Frame<'_>) {
        let Some((index, line)) = f.timeline.and_then(|t| t.at(f.position)) else {
            return;
        };
        let beats = line.beats();
        let count = beats.partition_point(|b| b.at <= f.position);
        if count == 0 {
            return;
        }
        let last = count - 1;
        let (treatment, start) = composition(index, beats, count, line.end);
        let (enter, fade) = pop_windows(beats, last, line.end);
        let elapsed = f.position - beats[last].at;
        let slide = slide_remaining(elapsed, enter, f.reduced);
        let opacity = f.scene_progress
            * if !f.reduced && f.position >= fade {
                (line.end - f.position) as f64 / (line.end - fade) as f64
            } else {
                1.
            };
        let cx = area.mid();
        let cy = area.y + area.h * 0.5;
        let current = &line.text[beats[start].bytes.start..beats[last].bytes.end];
        let active = beats[last].bytes.start - beats[start].bytes.start;
        match treatment {
            Treatment::Jumbo => {
                let color = [LIME, CYAN, PINK, LIME][last % 4];
                self.pop_text(
                    c, area, current, current, 0, color, opacity, slide, treatment,
                );
            }
            Treatment::Inset => {
                let half = 0.39 + slide * 0.11;
                c.panel(
                    Rect::new(
                        cx - area.w * half,
                        cy - area.h * half,
                        area.w * half * 2.,
                        area.h * half * 2.,
                    ),
                    0.,
                    rgba(PINK, opacity),
                    None,
                );
                let inner = Rect::new(
                    cx - area.w * 0.17,
                    cy - area.h * 0.12,
                    area.w * 0.34,
                    area.h * 0.24,
                );
                self.pop_text(c, inner, current, current, 0, LIME, opacity, 0., treatment);
            }
            Treatment::Stack => {
                // The first beat already owns the upper half of the screen.
                for (row, beat) in beats[start..count].iter().enumerate() {
                    let text = &line.text[beat.bytes.clone()];
                    let rect = Rect::new(
                        area.x,
                        area.y + row as f64 * area.h * 0.5,
                        area.w,
                        area.h * 0.5,
                    );
                    self.pop_text(
                        c,
                        rect,
                        text,
                        text,
                        0,
                        if row == 0 { LIME } else { PINK },
                        opacity,
                        if row + start == last { slide } else { 0. },
                        treatment,
                    );
                }
            }
            Treatment::Phrase | Treatment::Multiline => {
                let mut end = ((start / 6 + 1) * 6).min(beats.len()).max(count);
                while end < beats.len() && beats[end - 1].at == beats[end].at {
                    end += 1;
                }
                let group = &line.text[beats[start].bytes.start..beats[end - 1].bytes.end];
                let two_rows = end - start >= 3
                    && end == beats.len()
                    && (end - start <= 4 || group.chars().count() > 26)
                    && beats[end - 2].at != beats[end - 1].at;
                let treatment = if two_rows {
                    Treatment::Multiline
                } else {
                    treatment
                };
                let fit = if two_rows {
                    line.text[beats[start].bytes.start..beats[end - 1].bytes.start].trim_end()
                } else {
                    group
                };
                let h = area.h * 0.162;
                let row = |offset: f64| Rect::new(area.x, cy + (offset - 0.5) * h, area.w, h);
                if two_rows && count == end {
                    self.pop_text(
                        c,
                        row(-0.5 * (1. - slide)),
                        fit,
                        fit,
                        0,
                        CYAN,
                        opacity,
                        0.,
                        treatment,
                    );
                    let lower = &current[active..];
                    self.pop_text(
                        c,
                        row(0.5 + slide * 0.5),
                        lower,
                        lower,
                        0,
                        PINK,
                        opacity,
                        slide,
                        treatment,
                    );
                } else {
                    self.pop_text(
                        c,
                        row(0.),
                        current,
                        fit,
                        active,
                        if active == 0 { PINK } else { LIME },
                        opacity,
                        slide,
                        treatment,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pop_text(
        &mut self,
        c: &Canvas,
        rect: Rect,
        text: &str,
        fit: &str,
        highlight: usize,
        ink: u32,
        opacity: f64,
        slide: f64,
        treatment: Treatment,
    ) {
        if text.is_empty() {
            return;
        }
        let style = Type::new(9, 128, INK);
        let mut bounds = [0; 4];
        unsafe {
            pango_layout_get_pixel_extents(
                self.layout(fit, style).ptr,
                &mut bounds,
                ptr::null_mut(),
            )
        };
        let [left, top, width, height] = bounds.map(f64::from);
        if width <= 0. || height <= 0. {
            return;
        }
        let layout = self.layout(text, style);
        let advance = f64::from(layout.w).max(1.);
        let y = -top - height * 0.5;
        c.saved(|| unsafe {
            cairo_translate(c.0, rect.mid(), rect.y + rect.h * 0.5);
            if !matches!(treatment, Treatment::Phrase | Treatment::Multiline) {
                let (w, h, slant) = match treatment {
                    Treatment::Stack => (0.81, 0.83, 0.20),
                    Treatment::Inset => (0.94, 0.84, 0.08),
                    _ => (0.90, 0.81, 0.065),
                };
                let sx = (rect.w * w / width).min(rect.h * h / height * 1.55);
                let sy = (rect.h * h / height).min(sx * 2.35);
                cairo_transform(c.0, &[1., 0., -slant, 1., 0., 0.]);
                if treatment == Treatment::Jumbo && width > height * 4. {
                    // Long solo words sweep across the frame, ending fully visible.
                    cairo_translate(c.0, -rect.w * 0.23 * slide, 0.);
                    cairo_scale(c.0, sx, sy);
                } else {
                    cairo_scale(c.0, sx * (1. - 0.43 * slide), sy);
                }
                layout.kinetic(c, -left - width * 0.5, y, rgba(ink, opacity));
                return;
            }
            // The reference holds the cap height while letters fan out.
            // Reserve room only for words already sung. At the margins the
            // previous run narrows continuously to make space for the next.
            let sy = (rect.h * 0.76 / height).min(rect.w * 1.45 / width)
                * if treatment == Treatment::Multiline {
                    1.1
                } else {
                    1.
                };
            let limit = rect.w * 0.93;
            let natural = rect.h / 100.;

            let mut pos = [0; 4];
            pango_layout_index_to_pos(layout.ptr, highlight as i32, &mut pos);
            let rtl = pos[2] < 0;
            let edge = (f64::from(pos[0]) / 1024.).clamp(0., advance);
            let prefix = if highlight == 0 {
                0.
            } else if rtl {
                advance - edge
            } else {
                edge
            };
            let (old_sx, new_sx) = run_scales(prefix, advance, natural, limit, slide);
            let old_width = prefix * old_sx;
            let new_width = (advance - prefix) * new_sx;
            let total = old_width + new_width;
            let seam = if rtl { new_width } else { old_width };
            cairo_transform(c.0, &[1., 0., -0.17, 1., -total * 0.5, 0.]);
            // Keep Pango shaping intact across syllables. Both sides share
            // one moving seam, so the incoming letters are visible on cue.
            let run = |right: bool, scale: f64, color: u32| {
                c.saved(|| {
                    let extent = total + rect.w;
                    c.clip(Rect::new(
                        if right { seam } else { seam - extent },
                        -rect.h,
                        extent,
                        2. * rect.h,
                    ));
                    cairo_translate(c.0, seam, 0.);
                    cairo_scale(c.0, scale, sy);
                    layout.kinetic(c, -edge, y, rgba(color, opacity));
                });
            };
            if highlight == 0 {
                cairo_scale(c.0, new_sx, sy);
                layout.kinetic(c, 0., y, rgba(ink, opacity));
            } else {
                run(rtl, old_sx, ink);
                run(!rtl, new_sx, PINK);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Line;

    #[test]
    fn new_letters_are_visible_and_never_push_the_phrase_out_of_frame() {
        for prefix in [0., 300., 900., 1150.] {
            let mut previous = 0.;
            for ms in 0..=120 {
                let (old, new) =
                    run_scales(prefix, 1200., 1., 900., slide_remaining(ms, 120, false));
                assert!(new > 0. && new >= previous - 1e-9);
                assert!(prefix * old + (1200. - prefix) * new <= 900. + 1e-9);
                previous = new;
            }
        }
    }

    #[test]
    fn slide_stops_without_reversing_or_overshooting() {
        let mut previous = slide_remaining(0, 130, false);
        assert_eq!(previous, 1.);
        for elapsed in 1..=150 {
            let remaining = slide_remaining(elapsed, 130, false);
            assert!((0.0..=previous).contains(&remaining));
            previous = remaining;
        }
        assert_eq!(previous, 0.);
        assert_eq!(slide_remaining(0, 0, false), 0.);
        assert_eq!(slide_remaining(0, 130, true), 0.);
    }

    #[test]
    fn treatments_follow_the_playback_position() {
        let line = Line::new(0, 3000, "reach the sky".into(), vec![]);
        assert_eq!(
            composition(0, line.beats(), 2, line.end),
            (Treatment::Jumbo, 1)
        );
        assert_eq!(
            composition(0, line.beats(), 3, line.end),
            (Treatment::Inset, 2)
        );
        assert_eq!(
            composition(1, line.beats(), 3, line.end),
            (Treatment::Phrase, 0)
        );
        let pair = Line::new(0, 1000, "all night".into(), vec![]);
        assert_eq!(
            composition(2, pair.beats(), 2, pair.end),
            (Treatment::Stack, 0)
        );
    }

    #[test]
    fn fast_words_stay_together_across_simultaneous_cues() {
        let mut beats: Vec<_> = (0..8)
            .map(|i| Word {
                at: i * 90,
                end: (i + 1) * 90,
                bytes: 0..1,
            })
            .collect();
        beats[6].at = beats[5].at;
        assert_eq!(pop_windows(&beats, 1, 720).0, 0);
        assert_eq!(composition(0, &beats, 7, 720), (Treatment::Phrase, 0));
        assert_eq!(composition(0, &beats, 8, 720), (Treatment::Phrase, 7));
    }
}
