use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::ops::Range;
use std::path::Path;
use std::time::Instant;

pub const MAX_LRC: usize = 512 * 1024;

#[derive(Debug)]
pub struct Word {
    pub at: u64,
    pub end: u64,
    pub bytes: Range<usize>,
}

#[derive(Debug)]
pub struct Line {
    pub start: u64,
    pub end: u64,
    pub text: String,
    pub words: Vec<Word>,
    beats: std::sync::OnceLock<Vec<Word>>,
}

impl Line {
    pub fn new(start: u64, end: u64, text: String, chunks: Vec<(u64, u64, String)>) -> Self {
        let mut words = Vec::with_capacity(chunks.len());
        let mut cursor = 0;
        for (at, until, chunk) in chunks {
            let chunk = chunk.trim();
            if chunk.is_empty() || at >= end {
                continue;
            }
            let Some(index) = text[cursor..].find(chunk) else {
                // Keep line timing when the provider supplies a different transcription.
                words.clear();
                break;
            };
            let first = cursor + index;
            cursor = first + chunk.len();
            if words.last().is_some_and(|word: &Word| word.at > at) {
                words.clear();
                break;
            }
            words.push(Word {
                at: at.max(start),
                end: until.clamp(at.max(start), end),
                bytes: first..cursor,
            });
        }
        Self {
            start,
            end,
            text,
            words,
            beats: Default::default(),
        }
    }

    fn split_beats(&self, bytes: Range<usize>, start: u64, end: u64, out: &mut Vec<Word>) {
        let parts = self.text[bytes].split_whitespace();
        let count = parts.clone().count() as u128;
        let time = |i: usize| {
            start + ((end.saturating_sub(start) as u128 * i as u128).div_ceil(count)) as u64
        };
        out.reserve(count as usize);
        out.extend(parts.enumerate().map(|(i, text)| {
            let offset = text.as_ptr() as usize - self.text.as_ptr() as usize;
            Word {
                at: time(i),
                end: time(i + 1),
                bytes: offset..offset + text.len(),
            }
        }));
    }

    pub fn beats(&self) -> &[Word] {
        if !self.words.is_empty() {
            return &self.words;
        }
        self.beats.get_or_init(|| {
            let mut beats = Vec::new();
            self.split_beats(0..self.text.len(), self.start, self.end, &mut beats);
            beats
        })
    }

    pub fn constellation_beats(&self) -> &[Word] {
        if self.words.is_empty() {
            return self.beats();
        }
        // With explicit timing, beats() always borrows words, leaving the cache
        // available for providers that timestamp whole phrases.
        let split = self.beats.get_or_init(|| {
            let mut beats = Vec::new();
            if self
                .words
                .iter()
                .any(|w| self.text[w.bytes.clone()].contains(char::is_whitespace))
            {
                for (i, word) in self.words.iter().enumerate() {
                    let end = self
                        .words
                        .get(i + 1)
                        .map_or(word.end, |next| word.end.min(next.at));
                    self.split_beats(word.bytes.clone(), word.at, end, &mut beats);
                }
            }
            beats
        });
        if split.is_empty() { &self.words } else { split }
    }

    pub fn word_at(&self, position: u64) -> Option<&Word> {
        let index = self.words.partition_point(|word| word.at <= position);
        self.words
            .get(index.checked_sub(1)?)
            .filter(|word| position < word.end)
    }
}

/// One camera move in Space. Multiple beats can share the same text layout.
#[derive(Debug)]
pub struct SpaceCue {
    pub line: usize,
    pub at: u64,
    pub end: u64,
    pub bytes: Range<usize>,
    pub beats: Vec<(u64, Range<usize>)>,
}

impl SpaceCue {
    fn append_line(cues: &mut Vec<Self>, index: usize, line: &Line, count: u64) {
        if count == 0 {
            return;
        }
        let first = cues.len();
        let mut append = |at: u64, end: u64, bytes: Range<usize>| {
            if let Some(prev) = cues.last_mut().filter(|p| p.line == index) {
                let span = at.saturating_sub(prev.at);
                let gap = at.saturating_sub(prev.end);
                let target = if prev.beats.is_empty() { 220 } else { 310 };
                // Never split simultaneous cues. Limit normal bursts to a short,
                // legible phrase and give sustained notes their own entrance.
                let join = span < target
                    && gap <= 80
                    && prev.beats.len() < 4
                    && end.saturating_sub(at) < 360
                    && line.text[prev.bytes.start..bytes.end]
                        .chars()
                        .take(19)
                        .count()
                        <= 18
                    && !line.text[prev.bytes.clone()].ends_with(['.', '!', '?', '。']);
                if prev.beats.last().map_or(prev.at, |beat| beat.0) == at {
                    if let Some(last) = prev.beats.last_mut() {
                        last.1.end = bytes.end;
                    }
                    prev.bytes.end = bytes.end;
                    prev.end = prev.end.max(end);
                    return;
                }
                if join {
                    if prev.beats.is_empty() {
                        prev.beats.push((prev.at, prev.bytes.clone()));
                    }
                    prev.bytes.end = bytes.end;
                    prev.end = end;
                    prev.beats.push((at, bytes));
                    return;
                }
            }
            cues.push(Self {
                line: index,
                at,
                end,
                bytes,
                beats: Vec::new(),
            });
        };
        if line.words.is_empty() {
            let span = line.end.saturating_sub(line.start);
            let time = |i: u64| {
                line.start + (u128::from(span) * u128::from(i)).div_ceil(u128::from(count)) as u64
            };
            for (i, text) in line.text.split_whitespace().enumerate() {
                let start = text.as_ptr() as usize - line.text.as_ptr() as usize;
                append(
                    time(i as u64),
                    time(i as u64 + 1),
                    start..start + text.len(),
                );
            }
        } else {
            for (i, word) in line.words.iter().enumerate() {
                // A provider may send just an onset. Keep that word visible
                // through the next cue instead of creating an empty interval.
                let next = line.words.get(i + 1).map_or(line.end, |next| next.at);
                let end = if word.end > word.at {
                    word.end.min(next)
                } else {
                    next
                };
                append(word.at, end, word.bytes.clone());
            }
        }
        // Attach a stranded pickup to the preceding burst, without pulling
        // a long sustained word into that burst.
        let mut write = first;
        for read in first..cues.len() {
            let current = &cues[read];
            if write > first
                && current.beats.is_empty()
                && current.end.saturating_sub(current.at) < 180
            {
                let (left, right) = cues.split_at_mut(read);
                let prev = &mut left[write - 1];
                let current = &mut right[0];
                if prev.beats.len() >= 2
                    && current.at <= prev.end.saturating_add(80)
                    && !line.text[prev.bytes.clone()].ends_with(['.', '!', '?', '。'])
                {
                    if prev.beats.len() < 4
                        && line.text[prev.bytes.start..current.bytes.end]
                            .chars()
                            .take(19)
                            .count()
                            <= 18
                    {
                        prev.beats.push((current.at, current.bytes.clone()));
                        prev.bytes.end = current.bytes.end;
                        prev.end = current.end;
                        continue;
                    }
                    // If the whole phrase would be too wide, rebalance 3+1
                    // into 2+2, or 4+1 into 3+2.
                    if prev.beats.len() >= 3 {
                        let (at, bytes) = prev.beats.pop().unwrap();
                        prev.end = at;
                        prev.bytes.end = prev.beats.last().unwrap().1.end;
                        current.beats =
                            vec![(at, bytes.clone()), (current.at, current.bytes.clone())];
                        current.at = at;
                        current.bytes.start = bytes.start;
                    }
                }
            }
            cues.swap(write, read);
            write += 1;
        }
        cues.truncate(write);
        // Bridge small pauses only. A blank line is an explicit break.
        for i in first.max(1)..cues.len() {
            let next = cues[i].at;
            if cues[i - 1].line + 1 >= index && next <= cues[i - 1].end.saturating_add(450) {
                cues[i - 1].end = next;
            }
        }
    }
}

// Aura uses a single sorted list across line breaks.
#[derive(Debug)]
pub struct AuraToken {
    pub at: f64,
    pub text: String,
    pub emphasis: bool,
    pub grouped: bool,
}

impl AuraToken {
    pub fn build(lines: &[Line]) -> Vec<Self> {
        let mut tokens = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let mut valid = Vec::new();
            let mut push = |at: u64, end: u64, text: &str| {
                let text = text.trim();
                let text = text.strip_suffix([',', '.', '!', '?']).unwrap_or(text);
                if !text.is_empty() {
                    valid.push((at as f64, end as f64, text.to_owned()));
                }
            };
            for word in line.beats() {
                push(word.at, word.end, &line.text[word.bytes.clone()]);
            }
            let mut j = 0;
            while j < valid.len() {
                let (at, end, word) = &valid[j];
                let mut text = word.clone();
                let mut next = j + 1;
                while next < valid.len()
                    && valid[next].0 - at < 140.
                    && (next - j < 3 || valid[next].0 == *at)
                {
                    text.push(' ');
                    text.push_str(&valid[next].2);
                    next += 1;
                }
                let last = next == valid.len();
                let grouped = next - j > 1;
                tokens.push(Self {
                    at: *at,
                    text,
                    grouped,
                    emphasis: i % 2 == 0 && last,
                });
                if last && i % 2 == 1 && !grouped {
                    let repeat = (at + (end - at) * 0.6)
                        .max(line.end as f64 - 650.)
                        .max(at + 140.);
                    if line.end as f64 - repeat >= 140. {
                        tokens.push(Self {
                            at: repeat,
                            text: format!("({word})"),
                            grouped: false,
                            emphasis: false,
                        });
                    }
                }
                j = next;
            }
        }
        tokens.sort_by(|a, b| a.at.total_cmp(&b.at));
        tokens
    }

    pub fn transition(tokens: &[Self], i: usize) -> f64 {
        let gap = tokens
            .get(i + 1)
            .map_or(f64::INFINITY, |next| next.at - tokens[i].at);
        if gap < 140. {
            0.
        } else {
            (gap * 0.42).min(190.)
        }
    }

    pub fn active(tokens: &[Self], position: u64) -> usize {
        tokens.partition_point(|t| t.at <= position as f64)
    }

    pub fn motion(
        tokens: &[Self],
        count: usize,
        position: u64,
        reduced: bool,
        snap: Option<u64>,
    ) -> (f64, f64) {
        if count == 0 {
            return (-2., 0.);
        }
        let i = count - 1;
        let duration = Self::transition(tokens, i);
        if reduced || duration == 0. || snap.is_some_and(|p| Self::active(tokens, p) == count) {
            return (i as f64, 0.);
        }
        let t = ((position as f64 - tokens[i].at) / duration).clamp(0., 1.);
        (
            i as f64 - (1. - t).powi(4),
            if t == 1. {
                0.
            } else {
                (std::f64::consts::PI * t).sin()
            },
        )
    }
}

pub const CONSTELLATION_SIZE: usize = 20;

#[derive(Debug)]
pub struct StarCue {
    pub at: u64,
    pub line: usize,
    pub word: usize,
    pub slot: usize,
}

#[derive(Debug)]
pub struct Timeline {
    stars: std::sync::OnceLock<Vec<StarCue>>,
    aura: std::sync::OnceLock<Vec<AuraToken>>,
    pub lines: Vec<Line>,
    pub duration: u64,
    space_cues: std::sync::OnceLock<Vec<SpaceCue>>,
    pub word_synced: bool,
}

impl Timeline {
    pub fn new(lines: Vec<Line>, duration: u64) -> Self {
        Self {
            word_synced: lines.iter().any(|line| !line.words.is_empty()),
            lines,
            duration,
            space_cues: Default::default(),
            aura: Default::default(),
            stars: Default::default(),
        }
    }

    pub fn aura_tokens(&self) -> &[AuraToken] {
        self.aura.get_or_init(|| AuraToken::build(&self.lines))
    }

    pub fn stars(&self) -> &[StarCue] {
        self.stars.get_or_init(|| {
            let mut cues = Vec::new();
            let mut slot = 0;
            let mut end = 0;
            for (i, line) in self.lines.iter().enumerate() {
                for (j, word) in line.constellation_beats().iter().enumerate() {
                    if word.at.saturating_sub(end) >= 1800 {
                        slot = 0;
                    }
                    cues.push(StarCue {
                        at: word.at,
                        line: i,
                        word: j,
                        slot,
                    });
                    slot = (slot + 1) % CONSTELLATION_SIZE;
                    end = word.end;
                }
            }
            cues
        })
    }

    pub fn clear_style_cues(&mut self) {
        self.stars.take();
        self.aura.take();
        self.space_cues.take();
    }

    pub fn space_cues(&self) -> &[SpaceCue] {
        self.space_cues.get_or_init(|| {
            let lines = &self.lines;
            let mut space_cues = Vec::new();
            for (index, line) in lines.iter().enumerate() {
                let count = if line.words.is_empty() {
                    line.text.split_whitespace().count()
                } else {
                    line.words.len()
                };
                SpaceCue::append_line(&mut space_cues, index, line, count as u64);
                // Overlapping provider lines hand off at the later line's start.
                if let Some(next) = lines.get(index + 1) {
                    while space_cues.last().is_some_and(|cue| cue.at >= next.start) {
                        space_cues.pop();
                    }
                    if let Some(last) = space_cues.last_mut() {
                        last.end = last.end.min(next.start);
                        if last.beats.len() > 1 {
                            last.beats.retain(|beat| beat.0 < next.start);
                            last.bytes.end = last.beats.last().unwrap().1.end;
                        }
                    }
                }
            }
            space_cues
        })
    }

    pub fn at(&self, position: u64) -> Option<(usize, &Line)> {
        let index = self
            .lines
            .partition_point(|line| line.start <= position)
            .checked_sub(1)?;
        let line = self.lines.get(index)?;
        (position < line.end && !line.text.is_empty()).then_some((index, line))
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let mut source = String::new();
        File::open(path)
            .and_then(|file| file.take((MAX_LRC + 1) as u64).read_to_string(&mut source))
            .map_err(|error| format!("Couldn’t read the lyrics: {error}"))?;
        if source.len() > MAX_LRC {
            return Err("Choose an LRC file under 512 KB.".into());
        }
        Self::parse(&source, None).ok_or_else(|| "No timed lyrics found in this file.".into())
    }

    pub(crate) fn parse(source: &str, duration: Option<u64>) -> Option<Self> {
        let offset = source
            .lines()
            .find_map(|line| {
                let tag = line
                    .trim()
                    .trim_start_matches('\u{feff}')
                    .strip_prefix('[')?
                    .split_once(']')?
                    .0;
                let (key, value) = tag.split_once(':')?;
                key.eq_ignore_ascii_case("offset")
                    .then(|| value.trim().parse::<i64>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        let mut rows = BTreeMap::new();
        // Charge repetitions before cloning the text or allocating word vectors.
        let mut remaining_bytes = 2 * MAX_LRC;
        let mut remaining_rows = 4096usize;
        for raw in source.lines() {
            let mut tail = raw.trim().trim_start_matches('\u{feff}').trim_start();
            let mut starts = Vec::new();
            while let Some((time, rest)) = leading_tag(tail, '[', ']') {
                starts.push(time);
                tail = rest.trim_start();
            }
            if starts.is_empty() {
                continue;
            }
            remaining_rows = remaining_rows.checked_sub(starts.len())?;
            remaining_bytes = remaining_bytes.checked_sub(tail.len().checked_mul(starts.len())?)?;
            if tail.len() > 8192 {
                return None;
            }
            let (lead, tags) = word_tags(tail);
            let text = std::iter::once(lead)
                .chain(tags.iter().map(|(_, chunk)| *chunk))
                .collect::<String>()
                .trim()
                .to_owned();
            if text.len() > 4096 {
                return None;
            }
            for &time in &starts {
                let shift = offset.saturating_add(time - starts[0]);
                let start = (time.saturating_add(offset)).max(0) as u64;
                let words = if tags.is_empty() {
                    Vec::new()
                } else {
                    let adjust = |time: i64| (time.saturating_add(shift)).max(0) as u64;
                    let mut words = vec![(start, adjust(tags[0].0), lead.to_owned())];
                    for (index, &(at, chunk)) in tags.iter().enumerate() {
                        let end = tags
                            .get(index + 1)
                            .map_or(u64::MAX, |(time, _)| adjust(*time));
                        words.push((adjust(at), end, chunk.to_owned()));
                    }
                    words
                };
                let last_tag = tags
                    .last()
                    .filter(|(_, chunk)| chunk.trim().is_empty())
                    .map(|(last, _)| last.saturating_add(shift).max(0) as u64);
                if rows
                    .get(&start)
                    .is_none_or(|(old, _, _): &(String, _, _)| old.is_empty())
                {
                    rows.insert(start, (text.clone(), words, last_tag));
                }
            }
        }
        let (&last, (_, _, last_tag)) = rows.last_key_value()?;
        let duration = duration.unwrap_or_else(|| last_tag.unwrap_or(last + 5000).max(last + 1));
        let mut rows = rows.into_iter().peekable();
        let mut lines = Vec::new();
        while let Some((start, (text, words, end))) = rows.next() {
            let limit = rows
                .peek()
                .map_or(duration, |(next, _)| *next)
                .min(duration);
            let end = end
                .filter(|&end| end > start)
                .map_or(limit, |end| end.min(limit));
            if start < end {
                lines.push(Line::new(start, end, text, words));
            }
        }
        lines
            .iter()
            .any(|line| !line.text.is_empty())
            .then(|| Self::new(lines, duration))
    }

    pub fn demo() -> Self {
        Self::parse(include_str!("afterglow.lrc"), Some(48_000)).expect("built-in lyric timing")
    }
}

fn leading_tag(text: &str, open: char, close: char) -> Option<(i64, &str)> {
    let (tag, tail) = text.strip_prefix(open)?.split_once(close)?;
    Some((timestamp(tag)?, tail))
}

fn timestamp(text: &str) -> Option<i64> {
    let (minutes, rest) = text.split_once(':')?;
    let (seconds, fraction) = rest.split_once(['.', ':']).unwrap_or((rest, ""));
    let digits = |value: &str| value.bytes().all(|byte| byte.is_ascii_digit());
    if !(1..=4).contains(&minutes.len())
        || seconds.len() != 2
        || fraction.len() > 3
        || !digits(minutes)
        || !digits(seconds)
        || !digits(fraction)
        || (fraction.is_empty() && rest.len() != 2)
    {
        return None;
    }
    let seconds = seconds
        .parse::<i64>()
        .ok()
        .filter(|&seconds| seconds < 60)?;
    let millis = fraction.parse::<i64>().unwrap_or(0) * 10_i64.pow(3 - fraction.len() as u32);
    Some((minutes.parse::<i64>().ok()? * 60 + seconds) * 1000 + millis)
}

fn word_tags(text: &str) -> (&str, Vec<(i64, &str)>) {
    let mut tags = Vec::new();
    let mut start = 0;
    let mut timing = None;
    let mut lead = text;
    for (index, _) in text.match_indices('<') {
        let Some((at, tail)) = leading_tag(&text[index..], '<', '>') else {
            continue;
        };
        if let Some(previous) = timing {
            tags.push((previous, &text[start..index]));
        } else {
            lead = &text[..index];
        }
        timing = Some(at);
        start = text.len() - tail.len();
    }
    if let Some(at) = timing {
        tags.push((at, &text[start..]));
    }
    (lead, tags)
}

#[derive(Clone, Copy)]
pub struct Clock {
    pub anchor: Instant,
    pub position: u64,
    pub rate: f64,
    pub duration: u64,
}

impl Clock {
    pub fn at(self, now: Instant) -> u64 {
        let offset =
            (now.saturating_duration_since(self.anchor).as_secs_f64() * self.rate * 1000.) as u64;
        let position = self.position.saturating_add(offset);
        if self.duration == 0 {
            position
        } else {
            position.min(self.duration)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aura_tokens_and_transitions() {
        let tokens = AuraToken::build(&[
            Line::new(
                0,
                1000,
                "a b c d go!".into(),
                vec![
                    (0, 40, "a".into()),
                    (40, 90, "b".into()),
                    (90, 110, "c".into()),
                    (110, 300, "d".into()),
                    (300, 1000, "go!".into()),
                ],
            ),
            Line::new(1000, 3000, "hello there?".into(), vec![]),
            Line::new(
                3000,
                3500,
                "a b c d".into(),
                ["a", "b", "c", "d"].map(|w| (3000, 3500, w.into())).into(),
            ),
        ]);
        // Line-only lyrics use evenly spaced beats, just like Constellation.
        let actual: Vec<_> = tokens
            .iter()
            .enumerate()
            .map(|(i, t)| {
                (
                    t.at,
                    t.text.as_str(),
                    t.emphasis,
                    t.grouped,
                    AuraToken::transition(&tokens, i),
                )
            })
            .collect();
        assert_eq!(
            actual,
            [
                (0., "a b c", false, true, 0.),
                (110., "d", false, false, 79.8),
                (300., "go", true, false, 190.),
                (1000., "hello", false, false, 190.),
                (2000., "there", false, false, 190.),
                (2600., "(there)", false, false, 168.),
                (3000., "a b c d", true, true, 190.),
            ]
        );
        assert_eq!(AuraToken::motion(&tokens, 1, 0, false, None), (0., 0.));
        assert_eq!(
            AuraToken::motion(&tokens, 3, 395, false, None),
            (1.9375, 1.)
        );
        assert_eq!(AuraToken::motion(&tokens, 3, 395, true, None), (2., 0.));
        assert_eq!(AuraToken::active(&tokens, 1999), 4);
        assert_eq!(AuraToken::active(&tokens, 2000), 5);
    }
    use std::time::Duration;

    #[test]
    fn repeated_lines_are_budgeted_before_expansion() {
        let source = format!("{}{}", "[00:01]".repeat(1000), "a".repeat(2048));
        assert!(Timeline::parse(&source, None).is_none());
        assert!(Timeline::parse(&"[00:01]x\n".repeat(4097), None).is_none());
    }

    #[test]
    fn lrc_offsets_repeats_and_unicode_word_ranges() {
        let lyrics = Timeline::parse(
            "\u{feff}[00:01.25][00:05.0]<00:01.250>夜が <00:01.75>明ける<00:02.25>\n[offset:+120]\n[00:08.00]\n[00:09:50]Dawn",
            None,
        ).unwrap();
        assert!(lyrics.at(1369).is_none());
        let (index, first) = lyrics.at(1370).unwrap();
        assert_eq!(index, 0);
        assert_eq!(
            &first.text[first.word_at(1880).unwrap().bytes.clone()],
            "明ける"
        );
        assert!(lyrics.at(2370).is_none());
        let (_, repeat) = lyrics.at(5120).unwrap();
        assert_eq!(repeat.words[1].at, 5620);
        assert!(lyrics.at(8250).is_none());
        let (index, dawn) = lyrics.at(9620).unwrap();
        assert!(dawn.words.is_empty());
        assert_eq!(lyrics.space_cues()[4].line, index);
        assert_eq!(lyrics.space_cues().len(), 5);
    }

    #[test]
    fn clock_pauses_and_clamps_at_end() {
        let anchor = Instant::now();
        let clock = Clock {
            anchor,
            position: 400,
            rate: 1.25,
            duration: 1000,
        };
        assert_eq!(clock.at(anchor + Duration::from_millis(200)), 650);
        assert_eq!(clock.at(anchor + Duration::from_secs(2)), 1000);
        assert_eq!(
            Clock { rate: 0., ..clock }.at(anchor + Duration::from_secs(2)),
            400
        );
    }
}
