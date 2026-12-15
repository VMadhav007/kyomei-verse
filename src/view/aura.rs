// Native counterpart of PhoneDeck mobile/src/VoxelLyrics.tsx.
use super::*;
use crate::timeline::AuraToken;

fn interpolate(x: f64, stops: [f64; 5], values: [f64; 5]) -> f64 {
    let i = stops.partition_point(|&v| v < x).clamp(1, 4);
    let t = ((x - stops[i - 1]) / (stops[i] - stops[i - 1])).clamp(0., 1.);
    values[i - 1] + (values[i] - values[i - 1]) * t
}

// Reanimated's RGB interpolation uses gamma correction.
fn mix(a: Color, b: Color, t: f64) -> Color {
    let channel = |x: f64, y: f64| ((1. - t) * x.powf(2.2) + t * y.powf(2.2)).powf(1. / 2.2);
    (channel(a.0, b.0), channel(a.1, b.1), channel(a.2, b.2), 1.)
}

const STACK: [f64; 5] = [-2., -1., 0., 1., 2.];
const OFFSETS: [f64; 5] = [-0.266, -0.172, 0., 0.156, 0.266];

impl Renderer {
    pub(super) fn aura(&mut self, c: &Canvas, area: Rect, f: &Frame<'_>) {
        let Some(tl) = f.timeline else { return };
        let tokens = tl.aura_tokens();
        let count = AuraToken::active(tokens, f.position);
        if count == 0 {
            return;
        }
        let index = count - 1;
        let (cursor, stretch) =
            AuraToken::motion(tokens, count, f.position, f.reduced, f.snap_position);
        let size = (area.w * 0.19).min(area.h * 0.24).round();
        let font = Type::new(
            if f.appearance.font == LyricFont::Default {
                10
            } else {
                4
            },
            120,
            INK,
        );
        for i in index.saturating_sub(2)..(index + 2).min(tokens.len()) {
            let token = &tokens[i];
            let rel = i as f64 - cursor;
            if rel.abs() >= 1.2 {
                continue;
            }
            let focus = 1. - rel.abs().min(1.);
            let opacity = interpolate(rel, [-1.2, -1., 0., 1., 1.2], [0., 0.9, 1., 0.9, 0.])
                * f.scene_progress;
            let scale = interpolate(rel, STACK, [0.12, 0.3, 1., 0.28, 0.12]);
            let y = area.y + area.h * (0.5 + interpolate(rel, STACK, OFFSETS));
            let skew = (-14_f64 * (-rel).clamp(0., 1.)).to_radians().tan();
            let rapid = token.grouped
                || AuraToken::transition(tokens, i) < 95.
                || (i > 0 && AuraToken::transition(tokens, i - 1) < 95.);
            let text = &token.text;
            let len = text.chars().count().max(1) as f64;
            let fs = size.min(area.w / (len * 0.76 + 0.9));
            let letters = i == index
                && !f.reduced
                && !rapid
                && len <= 11.
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"()'-".contains(&b));
            let (accent, secondary) = f.palette;
            let base = mix(
                rgb(if token.emphasis { 0x7a1010 } else { accent }),
                rgb(secondary),
                1. - focus,
            );
            let mut color = mix(
                base,
                rgb(0xff6a1a),
                if i == index { stretch * 0.85 } else { 0. },
            );
            color.3 = opacity;
            let layout = self.layout(text, font);
            let width = f64::from(layout.w);
            // Keep a common baseline for the whole word, excluding Pango font padding.
            let mut ink = [0; 4];
            unsafe { pango_layout_get_pixel_extents(layout.ptr, &mut ink, ptr::null_mut()) };
            let center = f64::from(ink[1]) + f64::from(ink[3]) / 2.;
            let unit = fs / 120.;
            let fit = unit
                .min((area.w - fs * 0.38) / width.max(1.))
                .max(unit * 0.55);
            let row_width = if letters {
                (0..text.len())
                    .map(|n| f64::from(self.layout(&text[n..n + 1], font).w) * unit)
                    .sum()
            } else {
                width * fit
            };
            c.saved(|| unsafe {
                cairo_translate(c.0, area.mid(), y);
                cairo_scale(c.0, scale, scale * (1. + stretch * 0.22 * focus));
                cairo_transform(c.0, &[1., 0., skew, 1., 0., 0.]);
                let trail = stretch * focus;
                if !f.reduced && !rapid && trail > 0. {
                    c.saved(|| {
                        cairo_translate(c.0, 0., trail * fs * 0.14);
                        cairo_scale(c.0, unit, unit);
                        let mut ghost = color;
                        ghost.3 *= trail * 0.3;
                        self.layout(text, font)
                            .kinetic(c, -width / 2., -center, ghost);
                    });
                }
                if token.emphasis && focus > 0. {
                    let w = row_width + fs * 0.38;
                    let h = (fs * 1.03).round() + 4.;
                    c.panel(
                        Rect::new(-w / 2., -h / 2., w, h),
                        fs * 0.2,
                        rgba(0xf6b27c, opacity * focus),
                        None,
                    );
                }
                if letters {
                    let mut x = -row_width / 2.;
                    for n in 0..text.len() {
                        let glyph = self.layout(&text[n..n + 1], font);
                        let offset = n as f64 - (len - 1.) / 2.;
                        let arch = (offset * offset * 0.72).min(8.);
                        let wave = (cursor * PI + n as f64 * 0.8).sin() * stretch * 1.4;
                        let w = f64::from(glyph.w);
                        c.saved(|| {
                            cairo_translate(
                                c.0,
                                x + w * unit / 2.,
                                (arch + wave) * focus * fs / 72.,
                            );
                            cairo_rotate(c.0, (offset * 2.2 * focus).to_radians());
                            cairo_scale(c.0, unit, unit);
                            glyph.kinetic(c, -w / 2., -center, color);
                        });
                        x += w * unit;
                    }
                } else {
                    cairo_scale(c.0, fit, fit);
                    self.layout(text, font)
                        .kinetic(c, -width / 2., -center, color);
                }
            });
        }
    }
}
