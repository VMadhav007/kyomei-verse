use super::*;
use crate::timeline::Word;

// The cue is readable immediately. Only sustained words get a small accent.
pub(crate) fn poster_accent_ms(beats: &[Word], index: usize) -> u64 {
    let beat = &beats[index];
    let until = beats
        .get(index + 1)
        .map_or(beat.end, |next| next.at.min(beat.end));
    let gap = until.saturating_sub(beat.at);
    if gap < 180 || (index > 0 && beat.at - beats[index - 1].at < 130) {
        0
    } else {
        (gap / 3).min(100)
    }
}

// Keep simultaneous onsets on the same page, even across the normal cutoff.
fn page_for(beats: &[Word], count: usize) -> std::ops::Range<usize> {
    let mut start = 0;
    loop {
        let mut end = (start + 11).min(beats.len());
        while end < beats.len() && beats[end].at == beats[end - 1].at {
            end += 1;
        }
        if count <= end {
            return start..end;
        }
        start = end;
    }
}
const PINK: u32 = 0xff81af;
const WHITE: u32 = 0xfff2ff;

struct Tile {
    text: String,
    face: u8,
    ink: [i32; 4],
    x: f64,
    y: f64,
    scale: f64,
    boxed: bool,
    outline: bool,
}

pub(super) struct Poster {
    source: String,
    ranges: Vec<std::ops::Range<usize>>,
    tiles: Vec<Tile>,
    height: f64,
    width: f64,
}

fn connector(text: &str) -> bool {
    matches!(
        text,
        "a" | "an"
            | "and"
            | "of"
            | "to"
            | "the"
            | "in"
            | "on"
            | "at"
            | "from"
            | "for"
            | "with"
            | "by"
            | "as"
            | "or"
    )
}

impl Renderer {
    fn compose_poster(&mut self, source: &str, beats: &[Word]) -> Poster {
        let mut tiles: Vec<_> = beats
            .iter()
            .map(|beat| {
                let word = source[beat.bytes.clone()].trim();
                let small = beats.len() > 2 && connector(&word.to_lowercase());
                let text = if small {
                    word.to_lowercase()
                } else {
                    word.to_uppercase()
                };
                let face = if small { 3 } else { 6 };
                let layout = self.layout(&text, Type::new(face, 128, INK));
                let mut ink = [0; 4];
                unsafe { pango_layout_get_pixel_extents(layout.ptr, &mut ink, ptr::null_mut()) };
                ink[2] = ink[2].max(1);
                ink[3] = ink[3].max(1);
                Tile {
                    text,
                    face,
                    ink,
                    x: 0.,
                    y: 0.,
                    scale: 1.,
                    boxed: false,
                    outline: false,
                }
            })
            .collect();
        // Reserve the complete composition before revealing its first beat.
        let n = tiles.len();
        let hero = if n <= 3 {
            0
        } else {
            (0..n)
                .filter(|&i| tiles[i].face == 6)
                .max_by_key(|&i| {
                    tiles[i].text.chars().count().min(9) * 3 + usize::from(i > 0 && i + 1 < n) * 4
                })
                .unwrap_or(n / 2)
        };
        let mut y = 0.;
        let mut widest: f64 = 0.;
        for range in [0..hero, hero..hero + 1, hero + 1..n] {
            if range.is_empty() {
                continue;
            }
            let headline = range.start == hero;
            let mut x = 0.;
            let mut i = range.start;
            while i < range.end {
                let small = tiles[i].face == 3;
                let stack = small && i + 1 < range.end && tiles[i + 1].face == 3;
                let mut width: f64 = 0.;
                for j in 0..=usize::from(stack) {
                    let tile = &mut tiles[i + j];
                    tile.scale = if small { 0.42 } else { 1. };
                    tile.x = x;
                    tile.y = if stack {
                        j as f64 * 49.
                    } else if small {
                        48.
                    } else {
                        0.
                    };
                    width = width.max(tile.ink[2] as f64 * tile.scale);
                }
                x += width + 26.;
                i += 1 + usize::from(stack);
            }
            let width = x - 26.;
            let scale = (1000. / width).min(if headline {
                if n == 1 {
                    3.6
                } else if n <= 3 {
                    1.85
                } else {
                    2.55
                }
            } else if range.end <= hero {
                1.18
            } else {
                1.65
            });
            widest = widest.max(width * scale);
            let height = tiles[range.clone()]
                .iter()
                .map(|t| t.y + t.ink[3] as f64 * t.scale)
                .fold(0., f64::max);
            for i in range.clone() {
                let tile = &mut tiles[i];
                tile.x *= scale;
                tile.y = y + tile.y * scale;
                tile.scale *= scale;
                tile.boxed = !headline && i + 1 == hero && tile.face == 6 && range.len() > 1;
                tile.outline = n <= 4 && i == 1 && tile.face == 6;
            }
            y += height * scale + 29.;
        }
        Poster {
            source: source.into(),
            ranges: beats.iter().map(|b| b.bytes.clone()).collect(),
            tiles,
            height: y - 29.,
            width: if (2..=3).contains(&n) { 1000. } else { widest },
        }
    }

    pub(super) fn poster(&mut self, c: &Canvas, rect: Rect, f: &Frame<'_>) {
        let Some((_, line)) = f.timeline.and_then(|t| t.at(f.position)) else {
            return;
        };
        let all = line.beats();
        let count = all.partition_point(|b| b.at <= f.position);
        if count == 0 {
            return;
        }
        let range = page_for(all, count);
        let page = range.start;
        let beats = &all[range];
        let plan = self
            .poster_cache
            .take()
            .filter(|p| p.source == line.text && p.ranges.iter().eq(beats.iter().map(|b| &b.bytes)))
            .unwrap_or_else(|| self.compose_poster(&line.text, beats));
        let scale = (rect.w * 0.76 / 1000.).min(rect.h * 0.79 / plan.height);
        c.saved(|| unsafe {
            cairo_translate(
                c.0,
                rect.mid() - plan.width * 0.5 * scale,
                rect.y + (rect.h - plan.height * scale) * 0.5,
            );
            cairo_scale(c.0, scale, scale);
            cairo_transform(c.0, &[1., 0., -0.15, 1., plan.height * 0.075, 0.]);
            // The opening bar holds the rest of the first row while
            // the next words land on the row beneath it.
            if !f.reduced && (2..=3).contains(&beats.len()) {
                let first = &plan.tiles[0];
                let left = first.ink[2] as f64 * first.scale + 28.;
                if left < 920. {
                    c.panel(
                        Rect::new(left, 0., 1000. - left, first.ink[3] as f64 * first.scale),
                        0.,
                        rgba(PINK, 0.82 * f.scene_progress),
                        None,
                    );
                }
            }
            for (i, (tile, beat)) in plan.tiles.iter().zip(beats).enumerate() {
                let w = tile.ink[2] as f64 * tile.scale;
                let h = tile.ink[3] as f64 * tile.scale;
                let alpha = f.scene_progress;
                if beat.at > f.position {
                    if !f.reduced
                        && i == count - page
                        && beats.len() <= 4
                        && (i > 1 || beats.len() == 4)
                    {
                        c.panel(
                            Rect::new(tile.x, tile.y, w, h),
                            0.,
                            rgba(PINK, 0.82 * alpha),
                            None,
                        );
                    }
                    break;
                }
                let duration = if !f.reduced && page + i + 1 == count {
                    poster_accent_ms(all, page + i)
                } else {
                    0
                };
                let elapsed = f.position - beat.at;
                let drift = if elapsed < duration {
                    (1. - elapsed as f64 / duration as f64).powi(2)
                } else {
                    0.
                };
                let opacity = alpha;
                c.saved(|| {
                    cairo_translate(c.0, tile.x + w * 0.5, tile.y + h * 0.5);
                    let zoom = 1. + drift * 0.045;
                    cairo_scale(c.0, zoom, zoom);
                    if tile.boxed {
                        c.panel(
                            Rect::new(-w * 0.5 - 9., -h * 0.5 - 5., w + 18., h + 10.),
                            0.,
                            rgba(PINK, opacity),
                            None,
                        );
                    }
                    cairo_scale(c.0, tile.scale, tile.scale);
                    let x = -(tile.ink[0] as f64) - tile.ink[2] as f64 * 0.5;
                    let y = -(tile.ink[1] as f64) - tile.ink[3] as f64 * 0.5;
                    let layout = self.layout(&tile.text, Type::new(tile.face, 128, INK));
                    if tile.outline && !tile.boxed {
                        c.source(rgba(WHITE, opacity));
                        layout.append_outline(c, x, y);
                        cairo_set_line_width(c.0, 3.5);
                        cairo_set_line_join(c.0, 1);
                        cairo_stroke(c.0);
                    } else {
                        let color = if tile.boxed { 0x220f24 } else { WHITE };
                        layout.kinetic(c, x, y, rgba(color, opacity));
                    }
                });
            }
        });
        self.poster_cache = Some(plan);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_beats_survive_a_page_boundary() {
        let beats: Vec<_> = (0..15)
            .map(|i| Word {
                at: if i == 11 { 1000 } else { i * 100 },
                end: i * 100 + 100,
                bytes: 0..1,
            })
            .collect();
        assert_eq!(page_for(&beats, 10), 0..12);
        assert_eq!(page_for(&beats, 12), 0..12);
        assert_eq!(page_for(&beats, 13), 12..15);
        assert_eq!(poster_accent_ms(&beats, 10), 0);
        assert_eq!(poster_accent_ms(&beats, 11), 0);
    }
}
