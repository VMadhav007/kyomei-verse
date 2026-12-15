use super::*;

const W: i32 = 480;
const H: i32 = 300;

fn random(mut seed: u32) -> f64 {
    seed ^= seed >> 16;
    seed = seed.wrapping_mul(0x7feb352d);
    seed ^= seed >> 15;
    seed = seed.wrapping_mul(0x846ca68b);
    f64::from(seed ^ (seed >> 16)) / 4294967296.
}

fn noise(x: f64, y: f64) -> f64 {
    let smooth = |t: f64| t * t * (3. - 2. * t);
    let (u, v) = (smooth(x - x.floor()), smooth(y - y.floor()));
    let key = (y.floor() as i32 * 7919 + x.floor() as i32) as u32;
    let row = |i: u32| random(i) * (1. - u) + random(i.wrapping_add(1)) * u;
    row(key) * (1. - v) + row(key.wrapping_add(7919)) * v
}

// Only the diffuse gas is sampled at low resolution. Stars are sharp dots
// on the retained background layer, independent of the animation timer.
fn clouds() -> Surface {
    let surface = Surface::image(W, H);
    unsafe {
        cairo_surface_flush(surface.0);
        let data = cairo_image_surface_get_data(surface.0);
        if data.is_null() {
            return surface;
        }
        let stride = cairo_image_surface_get_stride(surface.0) as usize;
        for j in 0..H {
            let y = f64::from(j) / f64::from(H);
            for i in 0..W {
                let x = f64::from(i) / f64::from(W);
                let n = noise(x * 6. + 17., y * 4.)
                    + 0.43 * noise(x * 14., y * 9.)
                    + 0.18 * noise(x * 32., y * 20.)
                    + 0.07 * noise(x * 78., y * 45.)
                    - 0.84;
                let arc = |cx: f64, cy: f64, rx: f64, ry: f64| {
                    let d =
                        (((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2)).sqrt() - 1. + 0.37 * n;
                    (-d * d * 13.).exp()
                };
                let mist = arc(0.06, 0.82, 0.29, 0.39) * (1. - x).powi(3)
                    + arc(1.04, 0.94, 0.39, 0.59) * x.powi(3)
                    + 0.36 * arc(0.55, 0.18, 0.30, 0.52);
                let a = (mist * (1. + n * 0.76)).clamp(0., 1.2);
                let b = (0.45 + n).max(0.);
                let channel = |v: f64| v.clamp(0., 255.) as u32;
                let pixel = 0xff000000
                    | channel(9. + 10. * b + 65. * a + 96. * a * a) << 16
                    | channel(7. + 6. * b + 38. * a + 22. * a * a) << 8
                    | channel(28. + 33. * b + 179. * a);
                data.add(j as usize * stride + i as usize * 4)
                    .cast::<u32>()
                    .write(pixel);
            }
        }
        cairo_surface_mark_dirty(surface.0);
    }
    surface
}

fn ship(c: &Canvas, r: Rect, t: f64, blue: bool, opacity: f64) {
    let unit = r.h.min(r.w * 0.72);
    let phase = if blue { 0. } else { std::f64::consts::PI };
    let x = r.w * (0.74 + 0.085 * (t * 1.43 + phase).sin());
    let y = r.h * (0.47 + 0.061 * (0.91 * t).cos() + 0.132 * (t * 2.25 + phase).sin());
    let point = |u: f64| {
        (
            x - u * r.w,
            y + u * r.h * 0.79
                + unit * 0.086 * ((t * 2.25 + phase - u * 4.).sin() - (t * 2.25 + phase).sin()),
        )
    };
    let path: [_; 33] = std::array::from_fn(|i| point(i as f64 / 32.));
    let (beam, core, hull, wing) = if blue {
        (0x92ff28, 0xedffbf, 0x658fff, 0x304798)
    } else {
        (0xff39c7, 0xffc1ec, 0xff86af, 0x9f387b)
    };
    for (width, alpha, color) in [
        (0.021, 0.08, beam),
        (0.014, 0.21, beam),
        (0.008, 0.83, beam),
        (0.003, 0.97, core),
    ] {
        c.path(&path, unit * width, rgba(color, opacity * alpha));
    }
    c.saved(|| unsafe {
        cairo_translate(c.0, x, y);
        cairo_rotate(c.0, (y - path[1].1).atan2(x - path[1].0));
        cairo_scale(c.0, unit * 0.032, unit * 0.032);
        let face = |points: &[(f64, f64)], color| c.path(points, 0., rgba(color, opacity));
        face(
            &[
                (-0.2, 0.),
                (-0.65, -0.86),
                (0.56, -0.13),
                (0.63, 0.15),
                (-0.61, 0.69),
            ],
            wing,
        );
        face(
            &[(-0.4, -0.24), (0.44, -0.22), (1.78, 0.), (-0.36, 0.26)],
            hull,
        );
        face(&[(-0.36, 0.26), (1.78, 0.), (0.35, 0.36)], wing);
        face(
            &[(0.12, -0.17), (0.58, -0.13), (0.97, 0.), (0.25, 0.)],
            0x292353,
        );
        face(&[(-0.42, -0.24), (-0.65, -0.86), (0.07, -0.23)], hull);
        c.dot(-0.34, 0., 0.115, rgba(core, opacity));
    });
}

fn rocks(c: &Canvas, r: Rect, t: f64, opacity: f64) {
    for i in 0..13 {
        let s = i * 97 + 43;
        let depth = random(s);
        let x = (random(s + 1) - t * (0.025 + depth * 0.13)).rem_euclid(1.14) - 0.07;
        let y = (random(s + 2) + t * 0.052).rem_euclid(1.14) - 0.07;
        let radius = r.h * (0.005 + depth.powi(3) * 0.043);
        let vertices: [_; 9] = std::array::from_fn(|k| {
            let (sin, cos) = (k as f64 * TAU / 9. + t * 0.31).sin_cos();
            let len = radius * (0.68 + 0.4 * random(s + 3 + k as u32));
            (x * r.w + cos * len, y * r.h + sin * len)
        });
        c.path(&vertices, 0., rgba(0x292451, opacity));
        let peak = (x * r.w - radius * 0.25, y * r.h - radius * 0.29);
        for k in 0..9 {
            let p = vertices[k];
            let alpha =
                (0.16 + 0.31 * random(s + 15 + k as u32) - 0.21 * (p.1 - y * r.h) / radius).max(0.);
            c.path(
                &[peak, p, vertices[(k + 1) % 9]],
                0.,
                rgba(0xa6a4ee, alpha * opacity),
            );
        }
    }
}

impl Renderer {
    pub(super) fn orbit_background(&mut self, c: &Canvas, w: f64, h: f64) {
        let (gas, stars) = self.nebula.get_or_insert_with(|| {
            // An irregular tile keeps the star cache below one MiB at any window size.
            let stars = Surface::image(521, 449);
            stars.draw(|tile| {
                for i in 0..2200 {
                    let light = random(i * 5 + 1);
                    tile.dot(
                        random(i * 5 + 2) * 521.,
                        random(i * 5 + 3) * 449.,
                        0.38 + 0.82 * light.powi(5),
                        rgba(0xe0dcff, 0.22 + 0.63 * light),
                    );
                }
            });
            (clouds(), stars)
        });
        c.saved(|| unsafe {
            cairo_scale(c.0, w / f64::from(W), h / f64::from(H));
            cairo_set_source_surface(c.0, gas.0, 0., 0.);
            cairo_pattern_set_extend(cairo_get_source(c.0), 3);
            cairo_pattern_set_filter(cairo_get_source(c.0), CAIRO_FILTER_BILINEAR);
            cairo_paint(c.0);
        });
        c.saved(|| unsafe {
            let unit = (h / 850.).clamp(0.8, 1.8);
            cairo_scale(c.0, unit, unit);
            cairo_set_source_surface(c.0, stars.0, 0., 0.);
            cairo_pattern_set_extend(cairo_get_source(c.0), 1);
            cairo_paint(c.0);
        });
    }

    pub(super) fn orbit(&mut self, c: &Canvas, r: Rect, f: &Frame<'_>) {
        let t = if f.reduced {
            0.
        } else {
            f.position as f64 / 1000.
        };
        let alpha = f.scene_progress;
        c.saved(|| unsafe {
            c.clip(r);
            cairo_translate(c.0, r.x, r.y);
            rocks(c, r, t, alpha);
            ship(c, r, t, false, alpha);
            ship(c, r, t, true, alpha);
            let Some((line_index, line)) = f.timeline.and_then(|tl| tl.at(f.position)) else {
                return;
            };
            let beats = line.beats();
            let count = beats.partition_point(|b| b.at <= f.position);
            if count == 0 {
                return;
            }
            let onset = beats[count - 1].at;
            let first = beats[..count].partition_point(|b| b.at < onset) / 6 * 6;
            let shown = &beats[first..count.min(first + 6)];
            let last = &beats[count - 1];
            let span = beats.get(count).map_or(line.end, |b| b.at) - last.at;
            let progress = if f.reduced {
                1.
            } else {
                ((f.position - last.at) as f64 / (span as f64 * 0.85).clamp(1., 360.)).min(1.)
            };
            let ease = 1. - (1. - progress).powi(3);
            let depth = (shown.len() - 1) as f64 + ease;
            let unit = r.h.min(r.w * 0.72);
            let font = Type::new(9, 120, INK);
            for (i, beat) in shown.iter().enumerate() {
                let word = if i == 5 {
                    &line.text[beat.bytes.start..last.bytes.end]
                } else {
                    &line.text[beat.bytes.clone()]
                };
                let layout = self.layout(word, font);
                let age = (depth - i as f64 - 1.).max(0.);
                let lead = i == 0;
                let size = if lead {
                    0.201 / (1. + age * 0.38)
                } else {
                    0.125 / (1. + age * 0.16)
                };
                let scale = (unit * size / 120.).min(r.w * 0.79 / f64::from(layout.w).max(1.));
                let w = f64::from(layout.w) * scale;
                let h = f64::from(layout.h) * scale;
                let center = if lead {
                    0.525
                } else {
                    0.40 + 0.044 * ((i as f64) * 1.95).cos()
                };
                let x = (center * r.w - w * 0.5).clamp(r.w * 0.04, r.w * 0.96 - w);
                let gap = (0.174 - 0.018 * (depth - 2.).max(0.)).max(0.119);
                let y = r.h * 0.49 + unit * (i as f64 - (depth - 1.).max(0.) * 0.5) * gap;
                let active = i + 1 == shown.len();
                let marked = line_index.is_multiple_of(2)
                    && i == 3
                    && first + 5 <= beats.len()
                    && word.chars().take(6).count() < 6;
                let color = if marked {
                    0xf0edff
                } else if active {
                    0x9771fc
                } else {
                    0xd7d5ff
                };
                if marked {
                    c.panel(
                        Rect::new(
                            x - unit * 0.01,
                            y - unit * 0.063,
                            w + unit * 0.02,
                            unit * 0.126,
                        ),
                        0.,
                        rgba(0x8251f2, alpha),
                        None,
                    );
                }
                c.saved(|| {
                    cairo_translate(c.0, x, y - h * 0.5);
                    cairo_scale(c.0, scale, scale);
                    layout.kinetic(c, 0., 0., rgba(color, alpha));
                });
            }
        });
    }
}
