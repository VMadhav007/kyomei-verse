use super::*;

pub(crate) const FRAME_MS: u64 = 42;
// Only the soft, translucent layer uses a small fixed grid.
const WIDTH: usize = 384;
const HEIGHT: usize = 216;
const PALETTE_W: usize = 28;
const PALETTE_H: usize = 18;

pub(super) struct LiquidBackdrop {
    reflection: Surface,
    pub(super) accent: u32,
}

impl LiquidBackdrop {
    pub(super) fn new(w: f64, h: f64, paint: impl FnOnce(&Canvas, f64, f64)) -> Self {
        let scale = 160. / w.max(h);
        let width = (w * scale).round().max(2.) as usize;
        let height = (h * scale).round().max(2.) as usize;
        let blurred = Surface::image(width as i32, height as i32);
        blurred.draw(|canvas| paint(canvas, width as f64, height as f64));
        // Keep the existing accent extraction independent of the animation.
        blurred.blur(width, height);
        blurred.blur(width, height);
        // Low-pass the artwork before warping it. Even thin lettering and
        // high-contrast stripes become a smoothly varying colour field.
        let reflection = Surface::image(PALETTE_W as i32, PALETTE_H as i32);
        reflection.draw(|c| unsafe {
            cairo_scale(
                c.0,
                PALETTE_W as f64 / width as f64,
                PALETTE_H as f64 / height as f64,
            );
            cairo_set_source_surface(c.0, blurred.0, 0., 0.);
            cairo_pattern_set_filter(cairo_get_source(c.0), CAIRO_FILTER_BEST);
            cairo_paint(c.0);
        });
        reflection.blur(PALETTE_W, PALETTE_H);
        reflection.blur(PALETTE_W, PALETTE_H);
        Self {
            reflection,
            accent: album_accent(&blurred, width, height),
        }
    }

    // The static Album background shares this filtered artwork.
    pub(super) fn reflect(&self, c: &Canvas, rect: Rect, radius: f64, alpha: f64) {
        c.saved(|| unsafe {
            c.rounded(rect, radius);
            cairo_clip(c.0);
            cairo_translate(c.0, rect.x, rect.y);
            cairo_scale(c.0, rect.w / PALETTE_W as f64, rect.h / PALETTE_H as f64);
            cairo_set_source_surface(c.0, self.reflection.0, 0., 0.);
            let pattern = cairo_get_source(c.0);
            cairo_pattern_set_extend(pattern, 3);
            cairo_pattern_set_filter(pattern, CAIRO_FILTER_BILINEAR);
            cairo_paint_with_alpha(c.0, alpha);
        });
    }
}

// Keep both focal planes registered to the same cover. Only the boundary
// between them bends the image, leaving the clear regions stationary.
pub(super) struct LiquidArt {
    cover: Surface,
    reflection: Surface,
    mist: Surface,
    refracted: Surface,
    tint: u32,
    edge: Surface,
    last_phase: Option<u64>,
}

impl LiquidArt {
    pub(super) fn new(w: f64, h: f64, paint: impl FnOnce(&Canvas, f64, f64)) -> Self {
        let cover = Surface::image(w as i32, h as i32);
        cover.draw(|c| {
            c.source(rgb(0x100e13));
            c.paint();
            c.saved(|| paint(c, w, h));
            c.linear(
                (0., 0.),
                (0., h),
                &[
                    (0., rgba(0x070611, 0.65)),
                    (0.5, rgba(0x070611, 0.51)),
                    (1., rgba(0x070611, 0.375)),
                ],
            );
            c.paint();
        });
        // Downsample once for the narrow refractive band. The clear areas
        // are always drawn directly from the native-size cover.
        let reflection = Surface::image(WIDTH as i32, HEIGHT as i32);
        reflection.draw(|c| unsafe {
            cairo_scale(c.0, WIDTH as f64 / w, HEIGHT as f64 / h);
            cairo_set_source_surface(c.0, cover.0, 0., 0.);
            cairo_pattern_set_filter(cairo_get_source(c.0), CAIRO_FILTER_BILINEAR);
            c.paint();
        });
        let small = Surface::image(48, 27);
        small.draw(|c| unsafe {
            cairo_scale(c.0, 48. / WIDTH as f64, 27. / HEIGHT as f64);
            cairo_set_source_surface(c.0, reflection.0, 0., 0.);
            cairo_pattern_set_extend(cairo_get_source(c.0), 3);
            cairo_pattern_set_filter(cairo_get_source(c.0), CAIRO_FILTER_BEST);
            c.paint();
        });
        let tint = album_accent(&small, 48, 27);
        for _ in 0..3 {
            small.blur(48, 27);
        }
        let mist = Surface::image(WIDTH as i32, HEIGHT as i32);
        mist.draw(|c| unsafe {
            cairo_scale(c.0, WIDTH as f64 / 48., HEIGHT as f64 / 27.);
            cairo_set_source_surface(c.0, small.0, 0., 0.);
            cairo_pattern_set_extend(cairo_get_source(c.0), 3);
            cairo_pattern_set_filter(cairo_get_source(c.0), CAIRO_FILTER_BILINEAR);
            c.paint();
        });
        Self {
            cover,
            reflection,
            mist,
            tint,
            edge: Self::edge_texture(tint),
            refracted: Surface::image(WIDTH as i32, HEIGHT as i32),
            last_phase: None,
        }
    }

    pub(super) fn paint(&mut self, c: &Canvas, w: f64, h: f64, position: u64) {
        let phase = position / FRAME_MS;
        if self.last_phase != Some(phase) {
            self.refract((phase * FRAME_MS) as f32 / 1000.);
            self.last_phase = Some(phase);
        }
        c.saved(|| unsafe {
            // The cached cover is opaque. Copy it without reading the old frame.
            cairo_set_operator(c.0, 1); // CAIRO_OPERATOR_SOURCE
            cairo_set_source_surface(c.0, self.cover.0, 0., 0.);
            c.paint();
            cairo_set_operator(c.0, 2); // CAIRO_OPERATOR_OVER
            cairo_scale(c.0, w / WIDTH as f64, h / HEIGHT as f64);
            cairo_set_source_surface(c.0, self.refracted.0, 0., 0.);
            cairo_pattern_set_extend(cairo_get_source(c.0), 3);
            cairo_pattern_set_filter(cairo_get_source(c.0), CAIRO_FILTER_BILINEAR);
            c.paint();
        });
    }

    fn refract(&mut self, t: f32) {
        // Oblique waves with independent velocities form drifting
        // pockets of frost. Evaluate the wave and normal on a coarse mesh.
        const STEP: usize = 4;
        let field = |x: usize, y: usize| {
            let u = x as f32 / WIDTH as f32;
            let v = y as f32 / HEIGHT as f32;
            let (a, da) = (6.7 * u + 2.2 * v + t * 0.83).sin_cos();
            let (b, db) = (3.1 * u - 5.6 * v - t * 0.51 + 1.3).sin_cos();
            let (d, dd) = (10.8 * u + 7.9 * v - t * 0.59 + 0.5).sin_cos();
            let (e, de) = (17.3 * u - 9.7 * v + t * 0.71).sin_cos();
            [
                a + 0.72 * b + 0.32 * d + 0.12 * e + 0.16,
                6.7 * da + 2.232 * db + 3.456 * dd + 2.076 * de,
                2.2 * da - 4.032 * db + 2.528 * dd - 1.164 * de,
            ]
        };
        let line = |y| std::array::from_fn::<_, { WIDTH / STEP + 1 }, _>(|x| field(x * STEP, y));
        let mut top = line(0);
        let highlight = blend(0xff000000 | self.tint, 0xfffff4ff, 172);
        unsafe {
            let pixels = |s: &Surface| {
                cairo_surface_flush(s.0);
                cairo_image_surface_get_data(s.0).cast::<u32>()
            };
            let (src, blur, dst) = (
                pixels(&self.reflection),
                pixels(&self.mist),
                pixels(&self.refracted),
            );
            if src.is_null() || blur.is_null() || dst.is_null() {
                return;
            }
            // All three are private, distinct Cairo ARGB32 images of equal size.
            let src = std::slice::from_raw_parts(src, WIDTH * HEIGHT);
            let blur = std::slice::from_raw_parts(blur, WIDTH * HEIGHT);
            let dst = std::slice::from_raw_parts_mut(dst, WIDTH * HEIGHT);
            for y0 in (0..HEIGHT).step_by(STEP) {
                let bottom = line(y0 + STEP);
                for y in y0..y0 + STEP {
                    let fy = (y - y0) as f32 / STEP as f32;
                    let node = |x: usize| {
                        std::array::from_fn::<_, 3, _>(|k| {
                            top[x][k] + fy * (bottom[x][k] - top[x][k])
                        })
                    };
                    let mut left = node(0);
                    for x0 in (0..WIDTH).step_by(STEP) {
                        let right = node(x0 / STEP + 1);
                        for x in x0..x0 + STEP {
                            let fx = (x - x0) as f32 / STEP as f32;
                            let [z, nx, ny] =
                                std::array::from_fn(|k| left[k] + fx * (right[k] - left[k]));
                            let i = y * WIDTH + x;
                            if z <= -0.56 {
                                dst[i] = 0;
                                continue;
                            }
                            if z >= 0.58 {
                                dst[i] = blend(blur[i], highlight, 9);
                                continue;
                            }
                            let fog = ((z + 0.56) * 0.88).clamp(0., 1.);
                            let fog = fog * fog * (3. - 2. * fog);
                            let lens = 1. / (1. + z * z * 48.);
                            let mut glass = 0;
                            if lens > 0.04 {
                                let bend = lens * lens;
                                let sx = ((x as f32 + nx * 0.375 * bend) * 256.)
                                    .clamp(0., ((WIDTH - 1) * 256 - 1) as f32)
                                    as usize;
                                let sy = ((y as f32 + ny * 0.55 * bend) * 256.)
                                    .clamp(0., ((HEIGHT - 1) * 256 - 1) as f32)
                                    as usize;
                                let j = (sy >> 8) * WIDTH + (sx >> 8);
                                let sample =
                                    |j: usize| blend(src[j], src[j + 1], (sx & 255) as u32);
                                let sample = blend(sample(j), sample(j + WIDTH), (sy & 255) as u32);
                                // Premultiplied alpha lets Cairo interpolate the curved edges
                                // without resampling the underlying artwork.
                                glass = blend(0, sample, (bend * 185.) as u32);
                            }
                            let color = blend(glass, blur[i], (fog * 256.) as u32);
                            let specular = ((ny - nx) * 0.085).clamp(0., 1.);
                            let sheen = lens * lens * (6. + specular * 46. * lens);
                            dst[i] = blend(color, highlight, (sheen + fog * 9.) as u32);
                        }
                        left = right;
                    }
                }
                top = bottom;
            }
            cairo_surface_mark_dirty(self.refracted.0);
        }
    }

    // Precompute the glow across and along an edge. Each frame only has to
    // translate four narrow textured strips, even on a 4K display.
    fn edge_texture(tint: u32) -> Surface {
        let strip = Surface::image(256, 32);
        strip.draw(|c| {
            for row in 0..32 {
                let depth = row as f64;
                let alpha = 0.66 * (-depth * 1.4).exp() + 0.32 * (-depth * 0.14).exp();
                c.linear(
                    (0., 0.),
                    (256., 0.),
                    &[
                        (0., rgba(tint, 0.)),
                        (0.25, rgba(tint, alpha * 0.5)),
                        (0.5, rgba(0xfff4ff, alpha)),
                        (0.75, rgba(tint, alpha * 0.5)),
                        (1., rgba(tint, 0.)),
                    ],
                );
                unsafe {
                    cairo_rectangle(c.0, 0., depth, 256., 1.);
                    cairo_fill(c.0);
                }
            }
        });
        strip
    }

    // A moving reflection runs along the visible perimeter, inside the chrome.
    pub(super) fn rim(&self, c: &Canvas, r: Rect, position: u64) {
        let angle = position as f64 * 0.00057;
        let (dy, dx) = angle.sin_cos();
        let radius = 0.5 / (dx.abs().max(dy.abs()));
        let x = r.x + r.w * (0.5 + dx * radius);
        let y = r.y + r.h * (0.5 + dy * radius);
        let unit = (r.h / 720.).clamp(0.75, 2.);
        let reach = r.w.max(r.h) * 0.68;
        c.saved(|| unsafe {
            c.clip(r);
            cairo_rectangle(c.0, r.x, r.y, r.w, r.h);
            c.source(rgba(self.tint, 0.14));
            cairo_set_line_width(c.0, 2.);
            cairo_stroke(c.0);
            for (ox, oy, rotation, length) in [
                (r.x, r.y, 0., r.w),
                (r.right(), r.y, FRAC_PI_2, r.h),
                (r.right(), r.bottom(), PI, r.w),
                (r.x, r.bottom(), -FRAC_PI_2, r.h),
            ] {
                c.saved(|| {
                    cairo_translate(c.0, ox, oy);
                    cairo_rotate(c.0, rotation);
                    let (sin, cos) = rotation.sin_cos();
                    let u = (x - ox) * cos + (y - oy) * sin;
                    let v = (y - oy) * cos - (x - ox) * sin;
                    let strength = (1. - v.abs() / reach).clamp(0., 1.);
                    if strength == 0. {
                        return;
                    }
                    cairo_rectangle(c.0, 0., 0., length, 32. * unit);
                    cairo_clip(c.0);
                    cairo_translate(c.0, u - reach, 0.);
                    cairo_scale(c.0, reach / 128., unit);
                    cairo_set_source_surface(c.0, self.edge.0, 0., 0.);
                    cairo_paint_with_alpha(c.0, strength);
                });
            }
        });
    }
}

// Blend two pairs of colour channels in parallel using 8-bit weights.
#[inline]
fn blend(a: u32, b: u32, weight: u32) -> u32 {
    const MASK: u32 = 0x00ff00ff;
    let pair = |a: u32, b: u32| {
        (((a & MASK) * (256 - weight) + (b & MASK) * weight + 0x00800080) >> 8) & MASK
    };
    pair(a, b) | (pair(a >> 8, b >> 8) << 8)
}

fn album_accent(surface: &Surface, width: usize, height: usize) -> u32 {
    unsafe {
        cairo_surface_flush(surface.0);
        let data = cairo_image_surface_get_data(surface.0);
        if data.is_null() {
            return 0xfff4e5;
        }
        let stride = cairo_image_surface_get_stride(surface.0) as usize;
        let pixels = std::slice::from_raw_parts(data, stride * height);
        let mut total = [0.; 3];
        for row in pixels.chunks_exact(stride) {
            for px in row[..width * 4].as_chunks::<4>().0 {
                let pixel = u32::from_ne_bytes(*px);
                let rgb = [
                    ((pixel >> 16) & 255) as f64,
                    ((pixel >> 8) & 255) as f64,
                    (pixel & 255) as f64,
                ];
                let high = rgb.into_iter().fold(0., f64::max);
                let low = rgb.into_iter().fold(255., f64::min);
                let weight = high * (high - low);
                for (sum, channel) in total.iter_mut().zip(rgb) {
                    *sum += channel * weight;
                }
            }
        }
        let peak = total.into_iter().fold(0., f64::max);
        if peak <= f64::EPSILON {
            return 0xf0f0f0;
        }
        total.into_iter().fold(0, |rgb, channel| {
            (rgb << 8) | (120. + 135. * channel / peak).round() as u32
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_glass_preserves_native_pixel_detail() {
        let mut bg = LiquidArt::new(1920., 1080., |c, _, h| {
            c.source(rgb(0));
            c.paint();
            for x in (0..1920).step_by(2) {
                c.panel(Rect::new(x as f64, 0., 1., h), 0., WHITE, None);
            }
        });
        let screen = Surface::image(1920, 1080);
        screen.draw(|c| bg.paint(c, 1920., 1080., 0));
        unsafe {
            cairo_surface_flush(screen.0);
            let pixels = cairo_image_surface_get_data(screen.0).cast::<u32>();
            assert!(!pixels.is_null());
            let row = std::slice::from_raw_parts(pixels.add(540 * 1920), 1920);
            // A downsampled cover loses the alternating one-pixel stripes.
            assert!(
                row.windows(2)
                    .filter(|p| (p[0] & 255).abs_diff(p[1] & 255) > 100)
                    .count()
                    > 100
            );
        }
    }

    #[test]
    fn liquid_reuses_its_buffer_and_seeks_deterministically() {
        let mut bg = LiquidArt::new(1920., 1080., |c, w, h| {
            c.panel(Rect::new(0., 0., w, h), 0., rgb(0xffffff), None);
            c.panel(Rect::new(0., 0., w * 0.5, h), 0., rgb(0x000000), None);
        });
        let screen = Surface::image(1920, 1080);
        let mut render = |position| {
            screen.draw(|canvas| bg.paint(canvas, 1920., 1080., position));
            let target = bg.refracted.0;
            unsafe {
                cairo_surface_flush(target);
                let ptr = cairo_image_surface_get_data(target).cast::<u32>();
                assert!(!ptr.is_null());
                (
                    ptr,
                    std::slice::from_raw_parts(ptr, WIDTH * HEIGHT).to_vec(),
                )
            }
        };
        let (ptr, first) = render(0);
        assert_eq!(render(FRAME_MS - 1).1, first);
        let (next_ptr, next) = render(4100);
        assert_eq!(ptr, next_ptr);
        assert_ne!(first, next);
        assert_eq!(render(0).1, first);
        // The glass overlay should remain smooth across the black/white boundary.
        for row in first.as_chunks::<WIDTH>().0 {
            for pair in row.windows(2) {
                assert!((pair[0] & 255).abs_diff(pair[1] & 255) < 64);
            }
        }
    }
}
