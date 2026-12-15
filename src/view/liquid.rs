use super::*;

// A slow field of colour needs fewer updates than the foreground lyrics.
pub(crate) const FRAME_MS: u64 = 50;
const WIDTH: usize = 320;
const HEIGHT: usize = 180;
// Sample the wave at 1/32 pixel intervals. Outside the glass band we can
// copy the cover directly without sampling or blending a second row.
const SUBPIXELS: i32 = 32;
const RADIUS: i32 = HEIGHT as i32 * SUBPIXELS / 3;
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

// Keep a separate copy only while Liquid glass is selected. The static
// reflection is deliberately diffuse and cannot preserve the cover design.
pub(super) struct LiquidArt {
    profile: Vec<(i16, u8)>,
    cover: Surface,
    refracted: Surface,
    last_phase: Option<u64>,
}

impl LiquidArt {
    pub(super) fn new(w: f64, h: f64, paint: impl FnOnce(&Canvas, f64, f64)) -> Self {
        let cover = Surface::image(WIDTH as i32, HEIGHT as i32);
        cover.draw(|c| {
            c.source(rgb(0x100e13));
            c.paint();
            // Crop to the window's aspect ratio before using the fixed buffer.
            c.saved(|| unsafe {
                cairo_scale(c.0, WIDTH as f64 / w, HEIGHT as f64 / h);
                paint(c, w, h);
            });
            c.linear(
                (0., 0.),
                (0., HEIGHT as f64),
                &[
                    (0., rgba(0x090819, 0.62)),
                    (0.36, rgba(0x090819, 0.48)),
                    (0.68, rgba(0x090819, 0.54)),
                    (1., rgba(0x090819, 0.76)),
                ],
            );
            c.paint();
        });
        cover.blur(WIDTH, HEIGHT);
        let profile = (-RADIUS..=RADIUS)
            .map(|delta| {
                let d = delta as f32 / (HEIGHT as f32 * SUBPIXELS as f32);
                let fold = 1. / (1. + d * d * 86.);
                let taper = (2. - 2. * delta.abs() as f32 / RADIUS as f32).min(1.);
                let offset = 0.72 * fold * fold * d * HEIGHT as f32 * 256. * taper;
                let sheen = fold * fold * fold * 36.;
                (offset.round() as i16, sheen.round() as u8)
            })
            .collect();
        Self {
            profile,
            cover,
            refracted: Surface(unsafe {
                cairo_image_surface_create(1, WIDTH as i32, HEIGHT as i32)
            }),
            last_phase: None,
        }
    }

    pub(super) fn paint(&mut self, c: &Canvas, w: f64, h: f64, position: u64) {
        let phase = position / FRAME_MS;
        if self.last_phase != Some(phase) {
            self.refract((phase * FRAME_MS) as f64 / 1000.);
            self.last_phase = Some(phase);
        }
        c.saved(|| unsafe {
            cairo_scale(c.0, w / WIDTH as f64, h / HEIGHT as f64);
            cairo_set_source_surface(c.0, self.refracted.0, 0., 0.);
            let pattern = cairo_get_source(c.0);
            cairo_pattern_set_extend(pattern, 3);
            cairo_pattern_set_filter(pattern, CAIRO_FILTER_BILINEAR);
            cairo_paint(c.0);
        });
    }

    fn refract(&mut self, time: f64) {
        // Bend just the glass near a moving crest. The rest of the image
        // stays registered to the cover, so faces and lettering remain stable.
        let t = time as f32;
        let tide = 0.52 + 0.21 * (t * 0.41).sin();
        let columns: [i32; WIDTH] = std::array::from_fn(|x| {
            let u = x as f32 / (WIDTH - 1) as f32;
            let crest =
                tide + 0.15 * (u * 5.7 + t * 0.56).sin() + 0.055 * (u * 9.3 - t * 0.38).cos();
            (crest * HEIGHT as f32 * SUBPIXELS as f32).round() as i32
        });
        unsafe {
            cairo_surface_flush(self.cover.0);
            cairo_surface_flush(self.refracted.0);
            let src = cairo_image_surface_get_data(self.cover.0).cast::<u32>();
            let dst = cairo_image_surface_get_data(self.refracted.0).cast::<u32>();
            if src.is_null() || dst.is_null() {
                return;
            }
            // Private, equally sized 32-bit Cairo images with no row padding.
            let src = std::slice::from_raw_parts(src, WIDTH * HEIGHT);
            let dst = std::slice::from_raw_parts_mut(dst, WIDTH * HEIGHT);
            for (y, row) in dst.as_chunks_mut::<WIDTH>().0.iter_mut().enumerate() {
                let pos = (y as i32) * 256;
                for (x, (out, &crest)) in row.iter_mut().zip(&columns).enumerate() {
                    let index = y as i32 * SUBPIXELS - crest + RADIUS;
                    let Some(&(offset, sheen)) = self.profile.get(index as usize) else {
                        *out = src[y * WIDTH + x];
                        continue;
                    };
                    let sy = (pos + i32::from(offset)).clamp(0, ((HEIGHT - 1) * 256 - 1) as i32)
                        as usize;
                    let i = (sy >> 8) * WIDTH + x;
                    let sample = blend(src[i], src[i + WIDTH], (sy & 255) as u32);
                    *out = if sheen == 0 {
                        sample
                    } else {
                        blend(sample, 0xfff5e7ff, u32::from(sheen))
                    };
                }
            }
            cairo_surface_mark_dirty(self.refracted.0);
        }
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
    fn liquid_reuses_its_buffer_and_seeks_deterministically() {
        let mut bg = LiquidArt::new(1920., 1080., |c, w, h| {
            c.panel(Rect::new(0., 0., w, h), 0., rgb(0xffffff), None);
            c.panel(Rect::new(0., 0., w * 0.5, h), 0., rgb(0x000000), None);
        });
        let screen = Surface::image(320, 180);
        let mut render = |position| {
            screen.draw(|canvas| bg.paint(canvas, 320., 180., position));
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
        // The filtered black/white boundary must span multiple samples.
        for row in first.as_chunks::<WIDTH>().0 {
            for pair in row.windows(2) {
                assert!((pair[0] & 255).abs_diff(pair[1] & 255) < 64);
            }
        }
    }
}
