use super::*;

// Timings are measured on the lyric playback clock.
const HANDOFF_MS: u64 = 180;
const PHRASE_FADE_MS: u64 = 240;
const POINTS_PER_GROUP: usize = 15;
pub(crate) const BOUNCE_MS: u64 = 320;
const BOUNCE_PEAK: f64 = 0.36;
const LABEL_MS: u64 = 140;

struct Node<'a> {
    text: &'a str,
    at: u64,
    duration: u64,
    point: (f64, f64),
}

impl Node<'_> {
    fn landing_phase(&self, position: u64, reduced: bool) -> f64 {
        if reduced {
            return 1.;
        }
        let duration = self.duration.clamp(1, BOUNCE_MS);
        position.saturating_sub(self.at).min(duration) as f64 / duration as f64
    }
}

fn smoothstep(t: f64) -> f64 {
    t * t * (3. - 2. * t)
}

fn bounce_scale(phase: f64) -> f64 {
    if phase < BOUNCE_PEAK {
        0.75 + 0.70 * smoothstep(phase / BOUNCE_PEAK)
    } else {
        1. + 0.45 * (1. - smoothstep((phase - BOUNCE_PEAK) / (1. - BOUNCE_PEAK)))
    }
}

/// Ease-out cubic: fast start, soft landing.
fn progress(elapsed: u64, duration: u64) -> f64 {
    let t = (elapsed as f64 / duration as f64).clamp(0., 1.);
    1. - (1. - t).powi(3)
}

fn phrase_start(timeline: &Timeline, index: usize) -> usize {
    let mut first = index;
    while first > index - index % 3
        && !timeline.lines[first - 1].text.is_empty()
        && timeline.lines[first]
            .start
            .saturating_sub(timeline.lines[first - 1].end)
            < 1800
    {
        first -= 1;
    }
    first
}

fn phrase_nodes(
    timeline: &Timeline,
    first: usize,
    last: usize,
    position: u64,
    area: Rect,
    fullscreen: bool,
) -> Vec<Node<'_>> {
    let lines = &timeline.lines[first..=last];
    let mut counts = [0; 3]; // A phrase spans at most three lines.
    for (count, line) in counts.iter_mut().zip(lines) {
        *count = if line.words.is_empty() {
            usize::from(!line.text.is_empty() && line.start <= position)
        } else {
            line.words.partition_point(|word| word.at <= position)
        };
    }
    let total: usize = counts.iter().sum();
    let group_start = total.saturating_sub(1) / POINTS_PER_GROUP * POINTS_PER_GROUP;
    let mut nodes = Vec::with_capacity(total - group_start);
    let mut skip = group_start;
    for (line, count) in lines.iter().zip(counts) {
        let begin = skip.min(count);
        skip -= begin;
        for index in begin..count {
            let (text, at, end) = line
                .words
                .get(index)
                .map_or((line.text.as_str(), line.start, line.end), |word| {
                    (line.text[word.bytes.clone()].trim(), word.at, word.end)
                });
            // Offset the anchors into uneven clusters. The index alone chooses
            // a location, so later words cannot move an existing stroke.
            let anchors = [
                (0.35, 0.48),
                (0.49, 0.19),
                (0.62, 0.39),
                (0.76, 0.28),
                (0.71, 0.61),
                (0.53, 0.68),
                (0.43, 0.36),
                (0.25, 0.62),
                (0.17, 0.34),
                (0.30, 0.23),
                (0.24, 0.78),
                (0.41, 0.72),
                (0.58, 0.50),
                (0.84, 0.46),
                (0.79, 0.76),
            ];
            let slot = group_start + nodes.len();
            let (x, y) = anchors[slot % anchors.len()];
            let direction = if (first / 3).is_multiple_of(2) {
                x
            } else {
                1. - x
            };
            let phase = slot as f64 * 2.39996 + first as f64 * 0.61;
            let offset = if slot < anchors.len() { 0.025 } else { 0.066 };
            let spread = if fullscreen { 1.24 } else { 1. };
            let x = area.mid() + area.w * (direction - 0.5 + offset * phase.sin()) * spread;
            let y = area.y + area.h * (0.5 + (y - 0.5 + offset * phase.cos()) * spread);
            nodes.push(Node {
                text,
                at,
                duration: end.saturating_sub(at),
                point: (x, y),
            });
        }
    }
    nodes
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
        let end = timeline
            .lines
            .partition_point(|line| line.start <= f.position);
        let Some(index) = timeline.lines[..end]
            .iter()
            .rposition(|line| !line.text.is_empty())
        else {
            return;
        };
        let first = phrase_start(timeline, index);
        let start = timeline.lines[first].start;
        let elapsed = f.position.saturating_sub(start);
        let fade = if f.reduced {
            1.
        } else {
            progress(elapsed, PHRASE_FADE_MS)
        };
        if !trail
            && fade < 1.
            && first > 0
            && let Some(previous) = timeline.lines[..first]
                .iter()
                .rposition(|line| !line.text.is_empty())
        {
            let nodes = phrase_nodes(
                timeline,
                phrase_start(timeline, previous),
                previous,
                start.saturating_sub(1),
                area,
                f.fullscreen,
            );
            self.constellation_phrase(c, &nodes, area, f.position, 1. - fade, false, None);
        }
        let nodes = phrase_nodes(timeline, first, index, f.position, area, f.fullscreen);
        let stable = first == 0
            || nodes
                .last()
                .is_some_and(|n| n.at >= start.saturating_add(PHRASE_FADE_MS));
        if trail && !stable {
            return;
        }
        self.constellation_phrase(
            c,
            &nodes,
            area,
            f.position,
            if first == 0 { 1. } else { fade },
            f.reduced,
            stable.then_some(trail),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn constellation_phrase(
        &mut self,
        c: &Canvas,
        nodes: &[Node<'_>],
        area: Rect,
        position: u64,
        opacity: f64,
        reduced: bool,
        trail: Option<bool>,
    ) {
        let amount = |at, duration| {
            if reduced {
                1.
            } else {
                progress(position.saturating_sub(at), duration)
            }
        };

        let accent = self.frost.as_ref().map_or(0xfff4e5, |glass| glass.accent);
        let Some(last) = nodes.last() else {
            return;
        };
        let newest = last.at;
        let landed = |node: &Node| {
            reduced || node.at.saturating_add(node.duration.clamp(1, BOUNCE_MS)) <= newest
        };
        for (index, node) in nodes.iter().enumerate().skip(1) {
            if trail.is_some_and(|static_layer| static_layer != landed(node)) {
                continue;
            }
            // Start during expansion and keep moving into the star on its settling beat.
            let phase = node.landing_phase(position, reduced);
            let travel = ((phase - 0.15) / 0.85).clamp(0., 1.);
            let grow = travel * travel;
            let draw_stroke = |from: (f64, f64), width| {
                let end = (
                    from.0 + (node.point.0 - from.0) * grow,
                    from.1 + (node.point.1 - from.1) * grow,
                );
                if from != end {
                    c.path(&[from, end], width, rgb(accent));
                }
            };
            let previous = nodes[index - 1].point;
            draw_stroke(previous, 1.4);
            if index == 2 || (index >= 4 && !index.is_multiple_of(3)) {
                // Close a nearby triangle when the extra edge has room to breathe.
                let (x, y) = node.point;
                let distance = |(px, py): (f64, f64)| (x - px).hypot(y - py);
                let leg = distance(previous);
                let first = if index == 2 {
                    0
                } else {
                    index.saturating_sub(5).max(1)
                };
                let max_length = area.w * if index == 2 { 0.40 } else { 0.28 };
                let neighbor = nodes[first..index - 1]
                    .iter()
                    .map(|candidate| candidate.point)
                    .filter(|&(px, py)| {
                        let length = distance((px, py));
                        let cross =
                            ((previous.0 - x) * (py - y) - (previous.1 - y) * (px - x)).abs();
                        length < max_length && cross > 0.29 * length * leg
                    })
                    .min_by(|&a, &b| distance(a).total_cmp(&distance(b)));
                if let Some(point) = neighbor {
                    draw_stroke(point, 1.0);
                }
            }
        }

        let hero = (area.w * 0.060).clamp(28., 62.) as i32;
        for (i, node) in nodes.iter().enumerate() {
            let settled = landed(node)
                && nodes
                    .get(i + 1)
                    .is_some_and(|next| reduced || next.at.saturating_add(HANDOFF_MS) <= newest);
            if trail.is_some_and(|static_layer| static_layer != settled) {
                continue;
            }
            let recent = nodes.len() - 1 - i;
            let phase = node.landing_phase(position, reduced);
            let arrive = smoothstep((phase / BOUNCE_PEAK).min(1.));
            let hold = nodes
                .get(i + 1)
                .map_or(1., |next| 1. - amount(next.at, HANDOFF_MS));
            let emphasis = (0.68 + 0.32 * arrive) * hold;
            let trail_alpha = 0.86 + 0.10 * 0.76_f64.powf(recent as f64);
            let alpha = opacity * (trail_alpha + (1. - trail_alpha) * emphasis);
            let size = (4.5 + 5.5 * emphasis) * bounce_scale(phase);
            let (x, y) = node.point;
            let entrance = if recent == 0 { arrive } else { 1. };
            if emphasis > 0.01 {
                // The ring snaps outward as the word lands.
                let ring =
                    size + 7. + 8. * (1. - arrive) * (recent == 0) as u8 as f64 + 4. * arrive;
                c.radial(
                    x,
                    y,
                    ring * 2.5,
                    &[
                        (0., rgba(accent, 0.16 * alpha * entrance)),
                        (1., rgba(accent, 0.)),
                    ],
                );
                c.saved(|| unsafe {
                    cairo_new_sub_path(c.0);
                    cairo_arc(c.0, x, y, ring * 2.5, 0., TAU);
                    cairo_fill(c.0);
                });
                c.source(rgba(accent, 0.62 * alpha * emphasis * entrance));
                unsafe {
                    cairo_new_sub_path(c.0);
                    cairo_arc(c.0, x, y, ring, 0., TAU);
                    cairo_set_line_width(c.0, 1.);
                    cairo_stroke(c.0);
                }
            }
            // The focused star also spins a quarter turn as it lands.
            let turn = if recent == 0 {
                (1. - arrive) * TAU / 8.
            } else {
                0.
            };
            spark(
                c,
                x,
                y,
                size,
                accent,
                alpha * (0.36 + 0.64 * entrance),
                turn,
            );

            // Hairline flares through the focused node, as on the lock screen.
            if recent == 0 && emphasis > 0.01 {
                let reach = (size + 9.) * 2.6 * entrance;
                let a = rgba(accent, alpha * 0.55 * entrance);
                c.path(&[(x - reach, y), (x + reach, y)], 1., a);
                c.path(&[(x, y - reach * 0.8), (x, y + reach * 0.8)], 1., a);
            }

            let label_reveal = if reduced || recent != 0 {
                1.
            } else {
                progress(position.saturating_sub(node.at), LABEL_MS)
            };
            // The new word lands slightly oversized and settles, which reads as a pop.
            let pop = if recent == 0 {
                1. + 0.16 * (1. - arrive)
            } else {
                1.
            };
            let duration = ((node.duration as f64 - 180.) / 470.).clamp(0., 1.);
            let trail_size = (area.w * 0.032).clamp(26., 34.);
            let target = (f64::from(hero) - 8. + 12. * duration).max(trail_size + 5.);
            let trail_size = trail_size * (0.45 + 0.35 * duration);
            let scale = (trail_size + (target - trail_size) * emphasis) / f64::from(hero) * pop;
            let style = Type::new(4, hero, rgba(accent, alpha * label_reveal))
                .wrap(area.w * 0.58, 2)
                .centered();
            let layout = self.layout(node.text, style);
            let layout_width = layout.w;
            let half = f64::from(layout_width) / 2. * scale;
            let x = x.clamp(area.x + half, area.right() - half);
            let unscaled_height = f64::from(layout.h);
            let label_height = unscaled_height * scale;
            let y = (y + 10. + 16. * emphasis + 12. * (1. - label_reveal))
                .min(area.bottom() - label_height);
            c.saved(|| {
                unsafe {
                    cairo_translate(c.0, x, y);
                    cairo_scale(c.0, scale, scale);
                }
                let center_y = unscaled_height / 2.;
                if recent == 0 {
                    // Blur the glyphs at half resolution, then draw sharp text over them.
                    let padding = 12.;
                    let width = (f64::from(layout_width) / 2. + padding).ceil() as i32;
                    let height = (unscaled_height / 2. + padding).ceil() as i32;
                    // Wrapped Constellation layouts have their own cache key.
                    // Keep the glow as coverage so artwork changes can retint it.
                    if layout.word_mask.is_none() {
                        let glow = Surface::image(width, height);
                        glow.draw(|mask| unsafe {
                            cairo_translate(mask.0, f64::from(width) / 2., f64::from(height) / 2.);
                            cairo_scale(mask.0, 0.5, 0.5);
                            layout.text(
                                mask,
                                -f64::from(style.width) / 2.,
                                -center_y,
                                rgb(0xffffff),
                            );
                        });
                        glow.blur(width as usize, height as usize);
                        glow.blur(width as usize, height as usize);
                        layout.word_mask = Some(glow);
                    }
                    let glow = layout.word_mask.as_ref().unwrap();
                    c.saved(|| unsafe {
                        cairo_translate(c.0, -f64::from(width), center_y - f64::from(height));
                        cairo_scale(c.0, 2., 2.);
                        c.source(rgba(accent, 0.85 * alpha * label_reveal));
                        cairo_mask_surface(c.0, glow.0, 0., 0.);
                    });
                }
                layout.kinetic(c, -f64::from(style.width) / 2., 0., style.color);
            });
        }
    }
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
