use super::{Canvas, Frame, LyricFont, Rect, Renderer, Surface, Timeline, Type, rgb, rgba};

// Sample a continuous band of light around the screen. The angle controls
// colour, while distance from the glass edge controls rim and diffuse spill.
pub(super) struct Glow {
    surface: Surface,
    last_frame: Option<(u64, [u32; 3])>,
    grid: Vec<GlowPoint>,
}

// Geometry and spatial phases stay fixed when the lights move.
struct GlowPoint {
    distance: f32,
    angle: f32,
    rim: f32,
    waves: [(f32, f32); 3],
}

impl GlowPoint {
    fn new(i: i32) -> Self {
        let x = 2. * (i % GLOW_WIDTH) as f32 / (GLOW_WIDTH - 1) as f32 - 1.;
        let y = 2. * (i / GLOW_WIDTH) as f32 / (GLOW_HEIGHT - 1) as f32 - 1.;
        let (dx, dy) = (1. - x.abs(), 1. - y.abs());
        let distance = dx * dy / (dx.powi(4) + dy.powi(4) + 1e-12).sqrt().sqrt();
        Self {
            distance,
            angle: y.atan2(x),
            rim: (-distance * 34.).exp(),
            waves: [
                (x * 6. + y * 3.).sin_cos(),
                (y * 8. - x * 4.).sin_cos(),
                (x * 7. - y * 5. + std::f32::consts::FRAC_PI_2).sin_cos(),
            ],
        }
    }
}

impl Glow {
    pub(super) fn new() -> Self {
        Self {
            surface: Surface::image(GLOW_WIDTH, GLOW_HEIGHT),
            last_frame: None,
            grid: (0..GLOW_WIDTH * GLOW_HEIGHT).map(GlowPoint::new).collect(),
        }
    }

    pub(super) fn space_colors(accent: u32) -> [u32; 3] {
        [0xf459ff, mix(0xc4caff, accent, 0.12), 0xffe7db]
    }

    pub(super) fn album_colors((accent, secondary): (u32, u32)) -> [u32; 3] {
        [accent, secondary, mix(accent, secondary, 0.5)]
    }

    pub(super) fn frame(&mut self, colors: [u32; 3], phase: u64) -> &Surface {
        // A live palette can arrive after playback has stopped or while
        // reduced motion keeps the phase at zero.
        if self.last_frame != Some((phase, colors)) {
            self.render(colors, (phase * super::GLOW_FRAME_MS) as f64 / 1000.);
            self.last_frame = Some((phase, colors));
        }
        &self.surface
    }

    fn render(&mut self, colors: [u32; 3], time: f64) {
        let surface = &self.surface;
        let phase = time * 0.455 - 1.25 + 0.08 * (time * 0.85).sin();
        let lights = [
            (phase, colors[0], 5.9),
            (phase + 2.18 + 0.22 * (time * 0.6).sin(), colors[1], 6.8),
            (phase + 3.59 + 0.25 * (time * 0.48).cos(), colors[2], 7.5),
        ];
        let lights = lights.map(|(angle, color, focus)| {
            let (sin, cos) = angle.sin_cos();
            (
                sin,
                cos,
                [color >> 16, (color >> 8) & 255, color & 255],
                focus,
            )
        });
        // Colour only depends on angle. Evaluate the three lights once per
        // angular bin, then sample the table from the distorted coordinates.
        const BINS: usize = 2048;
        let mut colors = [[0_f32; 3]; BINS];
        for (i, rgb) in colors.iter_mut().enumerate() {
            let (sin, cos) = (i as f64 * std::f64::consts::TAU / BINS as f64).sin_cos();
            for (sy, cx, color, focus) in lights {
                let weight = ((sin * sy + cos * cx - 1.) * focus).exp() as f32;
                for (channel, value) in rgb.iter_mut().zip(color) {
                    *channel += weight * value as f32;
                }
            }
        }
        let oscillators = [0.87, -1.15, 1.3].map(|speed| {
            let (sin, cos) = (time * speed).sin_cos();
            (sin as f32, cos as f32)
        });
        // The renderer owns this ARGB32 image exclusively between Cairo draws.
        unsafe {
            super::cairo_surface_flush(surface.0);
            let ptr = super::cairo_image_surface_get_data(surface.0);
            if ptr.is_null() {
                return;
            }
            let stride = super::cairo_image_surface_get_stride(surface.0) as usize;
            let pixels = std::slice::from_raw_parts_mut(ptr, stride * GLOW_HEIGHT as usize);
            for (row, bytes) in pixels.chunks_exact_mut(stride).enumerate() {
                let start = row * GLOW_WIDTH as usize;
                let points = &self.grid[start..start + GLOW_WIDTH as usize];
                for (pixel, p) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(points) {
                    let oscillate = |i: usize| {
                        let (s, c) = p.waves[i];
                        let (st, ct) = oscillators[i];
                        s * ct + c * st
                    };
                    let wave = oscillate(0) + 0.55 * oscillate(1);
                    let angle = p.angle + p.distance * (0.38 * wave + 0.21);
                    let bin = (angle * (BINS as f32 / std::f32::consts::TAU) + BINS as f32 + 0.5)
                        as usize
                        % BINS;
                    let width = 0.295 + 0.091 * wave;
                    let bloom =
                        (0.47 + 0.08 * oscillate(2)) * (-(p.distance / width).powi(2)).exp();
                    let light = bloom + (0.34 + 0.11 * wave) * p.rim;
                    let [r, g, b] = colors[bin].map(|v| (v * light + 1.5).min(255.) as u32);
                    let b = (b + 2).min(255);
                    pixel.copy_from_slice(&(0xff000000 | r << 16 | g << 8 | b).to_ne_bytes());
                }
            }
            super::cairo_surface_mark_dirty(surface.0);
        }
    }
}
pub(super) const GLOW_WIDTH: i32 = 224;
pub(super) const GLOW_HEIGHT: i32 = 144;

fn mix(a: u32, b: u32, t: f64) -> u32 {
    let ch = |s: u32| {
        let (x, y) = (f64::from((a >> s) & 0xff), f64::from((b >> s) & 0xff));
        ((x + (y - x) * t).round() as u32) & 0xff
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

fn completed(timeline: &Timeline, position: u64) -> u64 {
    timeline
        .space_cues()
        .partition_point(|cue| cue.at <= position) as u64
}

struct Step<'a> {
    words: Vec<&'a str>,
    base: u64,
    advance: f64,
    speed: f64,
    /// 0 for a normal flight, 1 for a compact fast passage.
    rapid: f64,
    highlight: Option<std::ops::Range<usize>>,
}

fn step(timeline: &Timeline, position: u64) -> Option<Step<'_>> {
    let cues = timeline.space_cues();
    let base = cues
        .partition_point(|cue| cue.at <= position)
        .checked_sub(1)?;
    let cue = &cues[base];
    if position >= cue.end {
        return None;
    }
    let mut words = Vec::with_capacity(6);
    let mut end = cue.end;
    for next in cues[base..].iter().take(6) {
        if next.at > end {
            break;
        }
        words.push(&timeline.lines[next.line].text[next.bytes.clone()]);
        end = next.end;
    }

    let dur = (cue.end - cue.at) as f64;
    let elapsed = (position - cue.at) as f64;
    let grouped = cue.beats.len() > 1;
    let rapid = if grouped {
        1.
    } else {
        ((340. - dur) / 160.).clamp(0., 1.)
    };
    let highlight = grouped.then(|| {
        let index = cue.beats.partition_point(|beat| beat.0 <= position) - 1;
        let range = &cue.beats[index].1;
        range.start - cue.bytes.start..range.end - cue.bytes.start
    });
    // Spend most of a fast cue in focus. Never start the exit before the
    // last distinct beat has had a chance to land.
    let normal = (dur * 0.56).clamp(145., 280.).min(dur);
    let last = cue.beats.last().map_or(cue.at, |beat| beat.0);
    let compact = (dur * 0.32)
        .min(110.)
        .min((cue.end.saturating_sub(last) as f64 * 0.62).max(1.));
    let flight = normal + (compact - normal) * rapid;
    let t = ((elapsed - dur + flight) / flight).clamp(0., 1.);
    let drift = 0.12 - 0.10 * rapid;
    let advance = drift * elapsed / dur + (1. - drift) * t * t * (3. - 2. * t);
    let speed = 1000. * (drift / dur + (1. - drift) * 6. * t * (1. - t) / flight);
    Some(Step {
        words,
        base: base as u64,
        advance,
        speed,
        rapid,
        highlight,
    })
}

/// depth -> (scale, x, y, opacity, angle)
fn place(depth: f64, side: f64, unit: f64, w: f64, h: f64) -> (f64, f64, f64, f64, f64) {
    let scale = 0.43_f64.powf(depth.max(0.));
    let q = (-depth).clamp(0., 1.);
    let opacity = (1. - depth.max(0.) / 4.1).max(0.) * (1. - q * q).powi(2);
    (
        scale + 2.65 * q * q,
        side * unit * (0.38 + 0.57 * depth.clamp(0., 1.)) * scale + side * w * 0.1 * q * q,
        -unit * 1.21 * (1. - scale) + h * 0.57 * q * q,
        opacity,
        side * 0.055 * q,
    )
}

impl Renderer {
    pub(super) fn space_scene(&mut self, c: &Canvas, rect: Rect, f: &Frame<'_>) {
        let step = f.timeline.and_then(|timeline| step(timeline, f.position));
        let (travel, speed) = if f.reduced {
            (0., 0.)
        } else if let Some(step) = &step {
            (step.base as f64 + step.advance, step.speed)
        } else {
            (
                f.timeline
                    .map_or(0, |timeline| completed(timeline, f.position)) as f64,
                0.,
            )
        };
        self.space_stars(c, rect, f, travel, speed);
        if let Some(step) = &step {
            self.space_words(c, rect, f, step);
        }
    }

    fn space_stars(&self, c: &Canvas, rect: Rect, f: &Frame<'_>, travel: f64, words_per_sec: f64) {
        let time = if f.reduced {
            0.
        } else {
            f.position as f64 / 1000.
        };
        const IDLE: f64 = 0.35; // slow drift, depth/sec
        const WARP: f64 = 0.55; // extra depth per word advanced
        let boost = 0.54 + 0.46 * (words_per_sec / 5.).min(1.);
        let center = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.41);
        for i in 0..150_u32 {
            let sample = |salt: u32| {
                let bits = (i ^ salt).wrapping_mul(0x45d9f3b);
                f64::from((bits ^ (bits >> 16)) & 0xffff) / 65536.
            };
            let (sin, cos) = (sample(19) * std::f64::consts::TAU).sin_cos();
            let k = 0.13 + sample(91) * 0.32;
            // Position = idle drift over time + warp over words advanced (exact integral of speed).
            let depth =
                0.17 + (sample(73) - time * k * IDLE - travel * k * WARP).rem_euclid(1.) * 0.83;
            let radius = (0.015 + sample(57) * 0.5) * rect.w.max(rect.h);
            let project = |z| (center.0 + cos * radius / z, center.1 + sin * radius / z);
            let tip = project(depth);
            if !rect.contains(tip.0, tip.1) {
                continue;
            }
            let edge = (tip.0 - rect.x)
                .min(rect.right() - tip.0)
                .min(tip.1 - rect.y)
                .min(rect.bottom() - tip.1);
            let fade = ((depth - 0.17) / 0.18).min(1.) * (edge / 48.).min(1.);
            let opacity = (1. - depth) * 0.69 * boost * f.scene_progress * fade;
            let width = 0.7 + sample(11) * 1.05;
            if f.reduced {
                c.dot(tip.0, tip.1, width, rgba(0xe7daff, opacity));
            } else {
                // Streak length is the distance travelled during a short shutter time.
                let rate = k * (IDLE + WARP * words_per_sec);
                let tail = (rate * 0.026).clamp(0.004, 0.105);
                c.path(
                    &[project(depth + tail), tip],
                    width,
                    rgba(0xe7daff, opacity),
                );
            }
        }
    }

    fn space_words(&mut self, c: &Canvas, rect: Rect, f: &Frame<'_>, st: &Step<'_>) {
        let mut shutter = self.shutter.take();
        let advance = if f.reduced { 0. } else { st.advance };
        let speed = if f.reduced { 0. } else { st.speed };
        let face = if f.appearance.font == LyricFont::Default {
            5
        } else {
            4
        };
        let unit = (rect.w * 0.13).min(rect.h * 0.225);
        for (index, word) in st.words.iter().copied().enumerate().rev() {
            if f.reduced && index != 0 {
                continue;
            }
            let word = if f.reduced
                && let Some(range) = &st.highlight
            {
                &word[range.clone()]
            } else {
                word
            };
            let depth = index as f64 - advance;
            // Absolute parity, so a word keeps its side as it moves forward.
            let side = if f.reduced {
                0.
            } else if (st.base + index as u64).is_multiple_of(2) {
                -1.
            } else {
                1.
            };
            let layout = self.layout(word, Type::new(face, 100, rgb(0xffffff)));
            // Reuse glyph coverage across the animated trail transforms.
            const PADDING: i32 = 16;
            if layout.word_mask.is_none() && layout.w <= 4096 && layout.h <= 512 {
                let mask = Surface(unsafe {
                    super::cairo_image_surface_create(
                        2,
                        layout.w + 2 * PADDING,
                        layout.h + 2 * PADDING,
                    )
                });
                mask.draw(|canvas| {
                    layout.text(
                        canvas,
                        f64::from(PADDING),
                        f64::from(PADDING),
                        rgb(0xffffff),
                    )
                });
                layout.word_mask = Some(mask);
            }
            let width = f64::from(layout.w).max(1.);
            let limit = if word.contains(char::is_whitespace) {
                0.72
            } else {
                0.82
            };
            let base = (unit / 100.).min(rect.w * limit / width);
            let paint = |c: &Canvas, depth: f64, alpha: f64, trail: bool| {
                // Keep a dense phrase within the viewport while it dissolves.
                let exit = (-depth).clamp(0., 1.);
                let projection = if depth < 0. {
                    depth * (1. - 0.82 * st.rapid)
                } else {
                    depth
                };
                let (scale, x, y, opacity, angle) = place(projection, side, unit, rect.w, rect.h);
                let opacity = opacity * (1. - st.rapid * (exit / 0.85).min(1.).powi(2));
                if opacity * alpha <= 0.002 {
                    return;
                }
                // Smooth white -> lavender fade with depth (no hard colour pop).
                let color = mix(0xffffff, 0xc7cee9, (depth / 0.8).clamp(0., 1.));
                c.saved(|| unsafe {
                    super::cairo_translate(c.0, rect.mid() + x, rect.y + rect.h * 0.56 + y);
                    super::cairo_rotate(c.0, angle);
                    super::cairo_scale(c.0, base * scale, base * scale);
                    let x = -width / 2.;
                    let y = -f64::from(layout.h) / 2.;
                    let color = rgba(color, alpha * opacity * f.scene_progress);
                    // Draw the front words and any enlarged primary glyphs
                    // from the font so their edges stay sharp as they approach.
                    if index == 0
                        && !f.reduced
                        && !trail
                        && let Some(range) = &st.highlight
                    {
                        layout.kinetic(c, x, y, rgba(0xbfc9e5, color.3 * 0.68));
                        // Use the shaped glyph positions, including kerning and RTL.
                        let mut first = [0; 4];
                        let mut last = [0; 4];
                        let end = word[..range.end].char_indices().next_back().unwrap().0;
                        super::pango_layout_index_to_pos(
                            layout.ptr,
                            range.start as i32,
                            &mut first,
                        );
                        super::pango_layout_index_to_pos(layout.ptr, end as i32, &mut last);
                        let left = first[0].min(last[0] + last[2]);
                        let right = first[0].max(last[0] + last[2]);
                        c.clip(Rect::new(
                            x + f64::from(left) / 1024. - 1.,
                            y - 16.,
                            f64::from(right - left) / 1024. + 2.,
                            f64::from(layout.h) + 32.,
                        ));
                        layout.kinetic(c, x, y, color);
                    } else if !trail && (index < 2 || base * scale > 1.) {
                        layout.kinetic(c, x, y, color);
                    } else if let Some(mask) = &layout.word_mask {
                        c.source(color);
                        super::cairo_mask_surface(
                            c.0,
                            mask.0,
                            x - f64::from(PADDING),
                            y - f64::from(PADDING),
                        );
                    } else {
                        layout.kinetic(c, x, y, color);
                    }
                });
            };
            // Integrate the outgoing glyph over the shutter interval. Fade its
            // sharp pass as it accelerates so the streak has no hard leading edge.
            let blur = ((speed - 0.9) / 3.4).clamp(0., 1.) * (1. - st.rapid);
            if index == 0 && blur > 0. {
                let lag = (speed * 0.04).min(0.36);
                // Only the defocused shutter samples need a soft intermediate.
                // Keep the sharp glyph pass at native resolution.
                let ratio = (rect.w / 640.).max(1.);
                let top = (rect.h * 0.30).floor();
                let layer = shutter.get_or_insert_with(|| {
                    Surface::image(
                        (rect.w / ratio).ceil() as i32,
                        ((rect.h - top) / ratio).ceil() as i32,
                    )
                });
                layer.draw(|canvas| unsafe {
                    super::cairo_set_operator(canvas.0, 0); // CAIRO_OPERATOR_CLEAR
                    super::cairo_paint(canvas.0);
                    super::cairo_set_operator(canvas.0, 2); // CAIRO_OPERATOR_OVER
                    super::cairo_scale(canvas.0, 1. / ratio, 1. / ratio);
                    super::cairo_translate(canvas.0, 0., -top);
                    for sample in 0..6 {
                        let u = (f64::from(sample) + 0.25) / 6.;
                        paint(canvas, depth + lag * u, blur * (1. - u * 0.65) * 0.36, true);
                    }
                });
                c.saved(|| unsafe {
                    c.clip(Rect::new(0., top, rect.w, rect.h - top));
                    super::cairo_translate(c.0, 0., top);
                    super::cairo_scale(c.0, ratio, ratio);
                    super::cairo_set_source_surface(c.0, layer.0, 0., 0.);
                    super::cairo_paint(c.0);
                });
            }
            let sharp = if index == 0 { 1. - blur } else { 1. };
            paint(c, depth, sharp, false);
        }
        self.shutter = shutter;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Line;

    #[test]
    fn aura_refreshes_the_glow_when_a_palette_arrives_while_paused() {
        let mut glow = Glow::new();
        let mut render = |color, phase| {
            let surface = glow.frame(Glow::album_colors((color, color)), phase);
            unsafe {
                super::super::cairo_surface_flush(surface.0);
                let data = super::super::cairo_image_surface_get_data(surface.0).cast::<u32>();
                assert!(!data.is_null());
                std::slice::from_raw_parts(data, (GLOW_WIDTH * GLOW_HEIGHT) as usize).to_vec()
            }
        };
        let red = render(0xff0000, 0);
        let blue = render(0x0000ff, 0);
        assert!(red.iter().any(|p| (p >> 16 & 255) > 150));
        assert!(blue.iter().all(|p| (p >> 16 & 255) < 5));
        assert!(blue.iter().any(|p| (p & 255) > 150));
        assert!(blue != render(0x0000ff, 25));
        assert!(blue == render(0x0000ff, 0));
    }

    #[test]
    fn short_break_keeps_the_next_word_in_flight() {
        let timeline = Timeline::demo();
        for position in [19799, 19800, 19900, 19999] {
            let current = step(&timeline, position).unwrap();
            let next = step(&timeline, 20000).unwrap();
            assert_eq!(current.words[1], next.words[0]);
            assert_eq!(current.base + 1, next.base);
            assert!(current.advance < 1.);
        }
        assert!(step(&timeline, 19999).unwrap().advance > 0.99);
    }

    #[test]
    fn line_only_timing_respects_instrumental_breaks() {
        let timeline = Timeline::new(
            vec![
                Line::new(0, 1000, "one two".into(), vec![]),
                Line::new(3000, 4000, "three".into(), vec![]),
            ],
            4000,
        );
        assert_eq!(step(&timeline, 500).unwrap().words, ["two"]);
        assert!(step(&timeline, 1000).is_none());
        assert!(step(&timeline, 2500).is_none());
    }

    #[test]
    fn burst_uses_one_flight_but_preserves_each_onset() {
        let line = Line::new(
            0,
            1100,
            "we run to the light".into(),
            vec![
                (0, 130, "we".into()),
                (130, 250, "run".into()),
                (250, 350, "to".into()),
                (350, 450, "the".into()),
                (450, 1100, "light".into()),
            ],
        );
        let timeline = Timeline::new(vec![line], 1100);
        // Seek backward as well as forward. Highlighting follows the song clock.
        for (at, word) in [
            (0, "we"),
            (130, "run"),
            (250, "to"),
            (350, "the"),
            (129, "we"),
        ] {
            let frame = step(&timeline, at).unwrap();
            assert_eq!(frame.words, ["we run to the", "light"]);
            assert_eq!(&frame.words[0][frame.highlight.unwrap()], word);
            assert!(frame.advance < 0.03);
        }
        let sustained = step(&timeline, 450).unwrap();
        assert_eq!(sustained.words[0], "light");
        assert_eq!(sustained.rapid, 0.);
        assert_eq!(timeline.lines[0].words.len(), 5);
    }

    #[test]
    fn simultaneous_and_unicode_words_are_not_skipped() {
        let timeline = Timeline::new(
            vec![Line::new(
                0,
                500,
                "夜 が 明ける".into(),
                vec![
                    (0, 0, "夜".into()),
                    (0, 150, "が".into()),
                    (150, 500, "明ける".into()),
                ],
            )],
            500,
        );
        let cue = step(&timeline, 0).unwrap();
        assert_eq!(&cue.words[0][cue.highlight.unwrap()], "夜 が");
        let cue = step(&timeline, 150).unwrap();
        assert_eq!(&cue.words[0][cue.highlight.unwrap()], "明ける");
    }

    #[test]
    fn rapid_line_timing_is_continuous_and_keeps_all_words() {
        let timeline = Timeline::new(
            vec![Line::new(
                0,
                800,
                "one two three four five six seven eight".into(),
                vec![],
            )],
            800,
        );
        for (i, word) in timeline.lines[0].text.split_whitespace().enumerate() {
            let cue = step(&timeline, i as u64 * 100).unwrap();
            assert_eq!(&cue.words[0][cue.highlight.unwrap()], word);
        }
        for at in 0..800 {
            let cue = step(&timeline, at).unwrap();
            assert!(cue.advance.is_finite() && (0.0..=1.0).contains(&cue.advance));
        }
        assert!(step(&timeline, 800).is_none());
    }
}
