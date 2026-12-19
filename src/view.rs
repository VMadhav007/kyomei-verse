use crate::native::*;
use crate::timeline::Timeline;
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::ffi::CStr;
#[cfg(unix)]
use std::ffi::CString;

use std::path::Path;
use std::ptr;

#[cfg_attr(
    unix,
    link(
        name = "libgdk_pixbuf-2.0.so.0",
        kind = "dylib",
        modifiers = "+verbatim"
    )
)]
#[cfg_attr(windows, link(name = "gdk_pixbuf-2.0"))]
unsafe extern "C" {
    fn gdk_pixbuf_loader_set_size(loader: Handle, width: i32, height: i32);
    fn gdk_pixbuf_scale_simple(src: Handle, w: i32, h: i32, interpolation: i32) -> Handle;
    fn gdk_pixbuf_get_pixels(src: Handle) -> *const u8;
    fn gdk_pixbuf_get_rowstride(src: Handle) -> i32;
    fn gdk_pixbuf_get_n_channels(src: Handle) -> i32;
    fn gdk_pixbuf_loader_new() -> Handle;
    fn gdk_pixbuf_loader_write(
        loader: Handle,
        data: *const u8,
        len: usize,
        error: *mut Handle,
    ) -> i32;
    fn gdk_pixbuf_loader_close(loader: Handle, error: *mut Handle) -> i32;
    fn gdk_pixbuf_loader_get_pixbuf(loader: Handle) -> Handle;
    fn gdk_pixbuf_get_width(pixbuf: Handle) -> i32;
    fn gdk_pixbuf_get_height(pixbuf: Handle) -> i32;
}
#[cfg_attr(
    unix,
    link(name = "libgtk-4.so.1", kind = "dylib", modifiers = "+verbatim")
)]
#[cfg_attr(windows, link(name = "gtk-4"))]
unsafe extern "C" {
    fn gdk_cairo_set_source_pixbuf(cr: Handle, pixbuf: Handle, x: f64, y: f64);
}

pub const MAX_COVER: usize = 15 * 1024 * 1024;
const MAX_PIXELS: i64 = 16_777_216;

fn allowed_size(w: i32, h: i32) -> bool {
    (1..=8192).contains(&w) && (1..=8192).contains(&h) && i64::from(w) * i64::from(h) <= MAX_PIXELS
}

extern "C" fn prepare_cover(loader: Handle, w: i32, h: i32, data: Handle) {
    // The loader emits size-prepared synchronously before pixel allocation.
    // Request a thumbnail even when rejecting the source on close.
    let longest = w.max(h);
    if !allowed_size(w, h) {
        unsafe {
            *data.cast::<bool>() = true;
            gdk_pixbuf_loader_set_size(loader, 1, 1);
        }
    } else if longest > 2048 {
        unsafe {
            gdk_pixbuf_loader_set_size(
                loader,
                (w * 2048 / longest).max(1),
                (h * 2048 / longest).max(1),
            );
        }
    }
}

struct Cover(Handle, (u32, u32));
const DEFAULT_PALETTE: (u32, u32) = (0xe10600, 0xc8920a);

// Sample two contrasting colors once, from the same decoded image used by GTK.
fn album_colors(image: Handle) -> (u32, u32) {
    unsafe {
        let thumb = gdk_pixbuf_scale_simple(image, 8, 8, 2);
        if thumb.is_null() {
            return DEFAULT_PALETTE;
        }
        let pixels = gdk_pixbuf_get_pixels(thumb);
        let stride = gdk_pixbuf_get_rowstride(thumb) as usize;
        let channels = gdk_pixbuf_get_n_channels(thumb) as usize;
        let mut colors = Vec::with_capacity(64);
        if !pixels.is_null() && matches!(channels, 3 | 4) && stride >= 8 * channels {
            for y in 0..8 {
                for x in 0..8 {
                    let p = pixels.add(y * stride + x * channels);
                    if channels == 4 && *p.add(3) < 128 {
                        continue;
                    }
                    let rgb = [*p as i32, *p.add(1) as i32, *p.add(2) as i32];
                    let hi = *rgb.iter().max().unwrap();
                    let lo = *rgb.iter().min().unwrap();
                    if hi >= 48 {
                        colors.push((hi - lo + hi / 3, rgb));
                    }
                }
            }
        }
        g_object_unref(thumb);
        let Some(&(_, primary)) = colors.iter().max_by_key(|c| c.0) else {
            return DEFAULT_PALETTE;
        };
        let secondary = colors
            .iter()
            .max_by_key(|(_, rgb)| (0..3).map(|i| (rgb[i] - primary[i]).pow(2)).sum::<i32>())
            .unwrap()
            .1;
        let pack = |[r, g, b]: [i32; 3]| ((r << 16) | (g << 8) | b) as u32;
        (pack(primary), pack(secondary))
    }
}
impl Cover {
    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX_COVER || bytes.starts_with(b"GIF8") {
            return None;
        }
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            let w = i32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
            let h = i32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
            if !allowed_size(w, h) {
                return None;
            }
        }
        let mut rejected = false;
        unsafe {
            let loader = gdk_pixbuf_loader_new();
            if loader.is_null() {
                return None;
            }
            g_signal_connect_data(
                loader,
                c"size-prepared".as_ptr(),
                std::mem::transmute::<
                    extern "C" fn(Handle, i32, i32, Handle),
                    unsafe extern "C" fn(),
                >(prepare_cover),
                (&raw mut rejected).cast(),
                None,
                0,
            );
            let written =
                gdk_pixbuf_loader_write(loader, bytes.as_ptr(), bytes.len(), ptr::null_mut());
            let closed = gdk_pixbuf_loader_close(loader, ptr::null_mut());
            let image = gdk_pixbuf_loader_get_pixbuf(loader);
            let cover = (!rejected
                && written != 0
                && closed != 0
                && !image.is_null()
                && allowed_size(gdk_pixbuf_get_width(image), gdk_pixbuf_get_height(image)))
            .then(|| Self(g_object_ref(image), album_colors(image)));
            g_object_unref(loader);
            cover
        }
    }
}
impl Drop for Cover {
    fn drop(&mut self) {
        unsafe { g_object_unref(self.0) };
    }
}
pub fn valid_cover(bytes: &[u8]) -> bool {
    Cover::decode(bytes).is_some()
}

type Color = (f64, f64, f64, f64);
const fn rgb(hex: u32) -> Color {
    rgba(hex, 1.)
}
const fn rgba(hex: u32, alpha: f64) -> Color {
    (
        ((hex >> 16) & 255) as f64 / 255.,
        ((hex >> 8) & 255) as f64 / 255.,
        (hex & 255) as f64 / 255.,
        alpha,
    )
}
const WHITE: Color = rgb(0xffffff);
const INK: Color = WHITE;
const MUTED: Color = rgb(0xcccccc);
const QUIET: Color = rgb(0xa8a8a8);
const CHROME_TEXT: Color = rgb(0xf7f7f7);
const SURFACE: Color = rgb(0x080808);
const FOCUS: Color = rgb(0xffffff);
const ACCENT: Color = rgb(0xffffff);
const COVER_SIZE: i32 = 1024;
const CAIRO_FILTER_GOOD: i32 = 1;
const CAIRO_FILTER_BEST: i32 = 2;
const CAIRO_FILTER_BILINEAR: i32 = 4;

mod constellation;
pub(crate) use constellation::STAR_MS;
mod liquid;
mod orbit;
mod pop;
mod poster;
pub(crate) use pop::pop_windows;
pub(crate) use poster::poster_accent_ms;
mod aura;
mod space;
pub(crate) use liquid::FRAME_MS as LIQUID_FRAME_MS;
pub(crate) const GLOW_FRAME_MS: u64 = 40;
use liquid::LiquidBackdrop;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Sleeve,
    Constellation,
    Space,
    Poster,
    Pop,
    Orbit,
    Aura,
}

const TABS: [(Mode, Action, &str); 7] = [
    (Mode::Sleeve, Action::Sleeve, "Cover"),
    (Mode::Poster, Action::Poster, "Poster"),
    (Mode::Constellation, Action::Constellation, "Constellation"),
    (Mode::Space, Action::Space, "Space"),
    (Mode::Pop, Action::Pop, "Pop"),
    (Mode::Orbit, Action::Orbit, "Orbit"),
    (Mode::Aura, Action::Aura, "Aura"),
];

impl Mode {
    pub fn tab_index(self) -> f64 {
        TABS.iter().position(|t| t.0 == self).unwrap() as f64
    }

    pub fn background_slot(self) -> Option<usize> {
        match self {
            Self::Sleeve => Some(0),
            Self::Constellation => Some(1),
            Self::Poster => Some(2),
            Self::Space | Self::Orbit | Self::Aura | Self::Pop => None,
        }
    }
    pub fn aura_background(self, background: Background) -> bool {
        self == Self::Aura || (self == Self::Constellation && background == Background::Album)
    }

    pub fn frame_ms(self) -> u64 {
        match self {
            Self::Space => GLOW_FRAME_MS,
            Self::Aura | Self::Constellation => 16,
            _ => 33,
        }
    }

    pub fn immersive(self) -> bool {
        matches!(
            self,
            Self::Constellation | Self::Space | Self::Poster | Self::Pop | Self::Orbit | Self::Aura
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    #[default]
    Album,
    Liquid,
    Artwork,
    Midnight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LyricFont {
    #[default]
    Default,
    Perfections,
    DirtyStain,
    PromptBlack,
    NewYork,
}

#[cfg(unix)]
fn add_font(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let config = unsafe { FcConfigGetCurrent() };
    !config.is_null()
        && CString::new(path.as_os_str().as_bytes())
            .is_ok_and(|path| unsafe { FcConfigAppFontAddFile(config, path.as_ptr().cast()) != 0 })
}

#[cfg(windows)]
fn add_font(path: &Path) -> bool {
    use windows::Win32::Graphics::Gdi::{AddFontResourceExW, FR_PRIVATE};
    let name = windows::core::HSTRING::from(path.as_os_str());
    unsafe { AddFontResourceExW(&name, FR_PRIVATE, None) != 0 }
}

pub fn register_lyric_fonts() {
    let executable = std::env::current_exe().ok();
    // A packaged binary reads adjacent assets only. Cargo builds can also
    // use the checkout two levels above target/{debug,release}.
    let checkout = executable
        .as_deref()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .filter(|dir| dir.ends_with("target"))
        .and_then(Path::parent);
    for file in [
        "assets/BBHHegarty-Regular.ttf",
        "newyork/NewYork PERSONAL USE.otf",
        "gloock/Gloock-Regular.ttf",
    ] {
        for root in executable
            .as_deref()
            .and_then(Path::parent)
            .into_iter()
            .chain(checkout)
        {
            let path = root.join(file);
            if path.is_file() && add_font(&path) {
                break;
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Appearance {
    pub background: Background,
    pub font: LyricFont,
    pub menu_open: bool,
}

const MENU_ROW_HEIGHT: f64 = 33.;
const MENU_GROUPS: &[(&str, &[(Action, &str)])] = &[
    (
        "Background",
        &[
            (Action::Background(Background::Album), "Album color"),
            (Action::Background(Background::Liquid), "Liquid glass"),
            (Action::Background(Background::Artwork), "Full artwork"),
            (Action::Background(Background::Midnight), "Midnight"),
        ],
    ),
    (
        "Font",
        &[
            (Action::Font(LyricFont::Default), "Default"),
            (Action::Font(LyricFont::Perfections), "Perfections"),
            (Action::Font(LyricFont::DirtyStain), "Dirty Stain"),
            (Action::Font(LyricFont::PromptBlack), "Prompt Black"),
            (Action::Font(LyricFont::NewYork), "New York"),
        ],
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    Sleeve,
    Artwork,
    Menu,
    Background(Background),
    Font(LyricFont),
    Constellation,
    Space,
    Poster,
    Pop,
    Orbit,
    Aura,
    Fullscreen,
    Minimize,
    Close,
    Prev,
    Toggle,
    Next,
    Seek,
}

impl Action {
    pub fn is_playback(self) -> bool {
        matches!(self, Self::Prev | Self::Toggle | Self::Next | Self::Seek)
    }
}

#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
    fn right(self) -> f64 {
        self.x + self.w
    }
    fn bottom(self) -> f64 {
        self.y + self.h
    }
    fn mid(self) -> f64 {
        self.x + self.w / 2.
    }
    fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
}

#[derive(Clone, Copy)]
pub enum MotionLayer {
    Trail,
    Lyrics,
    Progress,
    Header,
}

pub const TITLE_BAR_HEIGHT: f64 = 56.;
const SUB_NAV_HEIGHT: f64 = 40.;
pub(crate) const FOOTER_HEIGHT: f64 = 116.;

pub struct Geometry {
    stage: Rect,
    footer: Rect,
    controls: [(Action, Rect); 17],
    menu: Option<Rect>,
}

fn notch_scale(visibility: f64) -> f64 {
    0.55 + 0.45 * visibility
}

impl Geometry {
    pub fn new(width: i32, height: i32, menu_open: bool) -> Self {
        let (width, height) = (f64::from(width), f64::from(height));
        let inset = if width < 900. { 24. } else { 32. };
        let footer = Rect::new(0., height - FOOTER_HEIGHT, width, FOOTER_HEIGHT);
        let stage = Rect::new(
            0.,
            TITLE_BAR_HEIGHT + SUB_NAV_HEIGHT,
            width,
            footer.y - TITLE_BAR_HEIGHT - SUB_NAV_HEIGHT,
        );
        let center = width / 2.;
        let seek_width = (width * 0.52).min(720.);
        let nav = center - 224.;
        let menu = menu_open.then(|| {
            let rows: usize = MENU_GROUPS.iter().map(|(_, options)| options.len()).sum();
            Rect::new(
                inset,
                58.,
                272.,
                24. + rows as f64 * MENU_ROW_HEIGHT + MENU_GROUPS.len() as f64 * 26.,
            )
        });
        let cover_area = footer.y - TITLE_BAR_HEIGHT;
        let size = (cover_area * 0.76).min(width * 0.39);
        let art = Rect::new(
            width * 0.085,
            TITLE_BAR_HEIGHT + (cover_area - size) / 2.,
            size,
            size,
        );
        let right = width - if width < 820. { 4. } else { 16. };
        let controls = [
            (Action::Sleeve, Rect::new(nav, 8., 55., 40.)),
            (Action::Poster, Rect::new(nav + 55., 8., 60., 40.)),
            (Action::Constellation, Rect::new(nav + 115., 8., 110., 40.)),
            (Action::Space, Rect::new(nav + 225., 8., 58., 40.)),
            (Action::Pop, Rect::new(nav + 283., 8., 48., 40.)),
            (Action::Orbit, Rect::new(nav + 331., 8., 56., 40.)),
            (Action::Aura, Rect::new(nav + 387., 8., 61., 40.)),
            (Action::Open, Rect::new(inset - 10., 10., 38., 36.)),
            (Action::Menu, Rect::new(inset + 30., 10., 38., 36.)),
            (Action::Minimize, Rect::new(right - 110., 10., 36., 36.)),
            (Action::Fullscreen, Rect::new(right - 73., 10., 36., 36.)),
            (Action::Close, Rect::new(right - 36., 10., 36., 36.)),
            (Action::Artwork, art),
            (
                Action::Prev,
                Rect::new(center - 96., footer.y + 4., 54., 54.),
            ),
            (
                Action::Toggle,
                Rect::new(center - 27., footer.y + 4., 54., 54.),
            ),
            (
                Action::Next,
                Rect::new(center + 42., footer.y + 4., 54., 54.),
            ),
            (
                Action::Seek,
                Rect::new(center - seek_width / 2., footer.y + 68., seek_width, 28.),
            ),
        ];
        Self {
            stage,
            footer,
            controls,
            menu,
        }
    }

    pub fn with_scene(mut self, progress: f64) -> Self {
        let inset = if self.stage.w < 900. { 24. } else { 32. };
        let thumbnail = Rect::new(inset, TITLE_BAR_HEIGHT + 8., 36., 36.);
        let cover = self.rect(Action::Artwork);
        let mix = |from, to| from + (to - from) * progress;
        for (action, rect) in &mut self.controls {
            if *action == Action::Artwork {
                *rect = Rect::new(
                    mix(cover.x, thumbnail.x),
                    mix(cover.y, thumbnail.y),
                    mix(cover.w, thumbnail.w),
                    mix(cover.h, thumbnail.h),
                );
            }
        }
        self
    }

    pub fn for_mode(mut self, mode: Mode) -> Self {
        if mode == Mode::Poster {
            for (action, rect) in &mut self.controls {
                if *action == Action::Artwork {
                    rect.x = -rect.w - 1.;
                }
            }
        }
        self
    }

    pub fn with_header(mut self, visibility: f64, scene: f64) -> Self {
        for (action, rect) in &mut self.controls {
            if *action == Action::Artwork {
                if scene == 1. {
                    rect.y -= (1. - visibility) * (TITLE_BAR_HEIGHT + 48.);
                }
            } else if !action.is_playback() {
                rect.y -= (1. - visibility) * TITLE_BAR_HEIGHT;
                if matches!(
                    action,
                    Action::Sleeve
                        | Action::Poster
                        | Action::Constellation
                        | Action::Space
                        | Action::Pop
                        | Action::Orbit
                        | Action::Aura
                ) {
                    let scale = notch_scale(visibility);
                    rect.x = self.stage.mid() + (rect.x - self.stage.mid()) * scale;
                    rect.w *= scale;
                }
            }
        }
        self
    }

    pub fn with_dock(mut self, visibility: f64) -> Self {
        // The transport fades in place. Keep hit targets still throughout the fade.
        let offset = if visibility > 0. { 0. } else { self.footer.h };
        self.footer.y += offset;
        for (action, rect) in &mut self.controls {
            if action.is_playback() {
                rect.y += offset;
            }
        }
        self
    }

    fn rect(&self, action: Action) -> Rect {
        self.controls
            .iter()
            .find(|(item, _)| *item == action)
            .expect("control geometry")
            .1
    }
    fn menu_rows(&self) -> impl Iterator<Item = (Action, &str, Rect)> + '_ {
        let mut y = self.menu.map_or(0., |rect| rect.y + 8.);
        self.menu.into_iter().flat_map(move |rect| {
            MENU_GROUPS.iter().flat_map(move |(_, options)| {
                y += 26.;
                options
                    .iter()
                    .map(move |&(action, label)| (action, label))
                    .enumerate()
                    .map({
                        let top = y;
                        y += options.len() as f64 * MENU_ROW_HEIGHT;
                        move |(index, (action, label))| {
                            (
                                action,
                                label,
                                Rect::new(
                                    rect.x + 8.,
                                    top + index as f64 * MENU_ROW_HEIGHT,
                                    rect.w - 16.,
                                    MENU_ROW_HEIGHT - 1.,
                                ),
                            )
                        }
                    })
            })
        })
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<Action> {
        if self.menu.is_some_and(|rect| rect.contains(x, y)) {
            return self
                .menu_rows()
                .find(|(_, _, rect)| rect.contains(x, y))
                .map(|(action, _, _)| action);
        }
        self.controls
            .iter()
            .find(|(_, rect)| rect.contains(x, y))
            .map(|(action, _)| *action)
    }

    pub fn keyboard_order(&self) -> impl Iterator<Item = Action> + '_ {
        self.controls
            .iter()
            .filter(|_| self.menu.is_none())
            .map(|&(action, _)| action)
            .chain(self.menu_rows().map(|(action, _, _)| action))
    }

    fn layer(&self, layer: MotionLayer) -> Rect {
        match layer {
            MotionLayer::Header => Rect::new(
                0.,
                0.,
                self.stage.w,
                self.menu.map_or(108., |m| m.bottom() + 2.),
            ),
            MotionLayer::Trail => self.stage,
            MotionLayer::Lyrics => {
                Rect::new(0., 0., self.footer.w, self.stage.bottom() + self.footer.h)
            }
            MotionLayer::Progress => {
                Rect::new(0., self.stage.bottom(), self.footer.w, self.footer.h)
            }
        }
    }

    pub fn allocation(&self, layer: MotionLayer) -> Allocation {
        let bounds = self.layer(layer);
        let (x, y) = (bounds.x.floor(), bounds.y.floor());
        Allocation {
            x: x as i32,
            y: y as i32,
            width: (bounds.right().ceil() - x).max(1.) as i32,
            height: (bounds.bottom().ceil() - y).max(1.) as i32,
        }
    }

    pub fn seek_fraction(&self, x: f64) -> f64 {
        let rect = self.rect(Action::Seek);
        ((x - rect.x) / rect.w).clamp(0., 1.)
    }
}

pub struct Frame<'a> {
    pub artwork: Option<(&'a str, &'a [u8])>,
    pub mode: Mode,
    pub appearance: Appearance,
    pub header_visibility: f64,
    pub dock_visibility: f64,
    pub scene_progress: f64,
    pub live: bool,
    pub fullscreen: bool,
    pub playing: bool,
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub source: &'a str,
    pub tab_position: f64,
    pub message: &'a str,
    pub notice: Option<&'a str>,
    pub timeline: Option<&'a Timeline>,
    pub position: u64,
    pub duration: u64,
    pub hover: Option<Action>,
    pub pressed: Option<Action>,
    pub focus: Option<Action>,
    pub toggle: bool,
    pub previous: bool,
    pub next: bool,
    pub seek: bool,
    pub reduced: bool,
    pub snap_position: Option<u64>,
}

struct Canvas(Handle);

impl Canvas {
    fn source(&self, (r, g, b, a): Color) {
        unsafe {
            cairo_set_source_rgba(self.0, r, g, b, a);
        }
    }
    fn set_pattern(&self, pattern: Handle, stops: &[(f64, Color)]) {
        unsafe {
            for &(offset, (r, g, b, a)) in stops {
                cairo_pattern_add_color_stop_rgba(pattern, offset, r, g, b, a);
            }
            cairo_set_source(self.0, pattern);
            cairo_pattern_destroy(pattern);
        }
    }
    fn linear(&self, begin: (f64, f64), end: (f64, f64), stops: &[(f64, Color)]) {
        let pattern = unsafe { cairo_pattern_create_linear(begin.0, begin.1, end.0, end.1) };
        self.set_pattern(pattern, stops);
    }
    fn radial(&self, x: f64, y: f64, radius: f64, stops: &[(f64, Color)]) {
        let pattern = unsafe { cairo_pattern_create_radial(x, y, 0., x, y, radius) };
        self.set_pattern(pattern, stops);
    }
    fn paint(&self) {
        unsafe {
            cairo_paint(self.0);
        }
    }
    fn rounded(&self, rect: Rect, radius: f64) {
        let Rect { x, y, w, h } = rect;
        let radius = radius.min(w / 2.).min(h / 2.).max(0.);
        unsafe {
            cairo_new_sub_path(self.0);
            cairo_arc(self.0, x + w - radius, y + radius, radius, -FRAC_PI_2, 0.);
            cairo_arc(
                self.0,
                x + w - radius,
                y + h - radius,
                radius,
                0.,
                FRAC_PI_2,
            );
            cairo_arc(self.0, x + radius, y + h - radius, radius, FRAC_PI_2, PI);
            cairo_arc(self.0, x + radius, y + radius, radius, PI, 3. * FRAC_PI_2);
            cairo_close_path(self.0);
        }
    }
    fn panel(&self, rect: Rect, radius: f64, fill: Color, stroke: Option<Color>) {
        self.rounded(rect, radius);
        self.source(fill);
        unsafe {
            if let Some(stroke) = stroke {
                cairo_fill_preserve(self.0);
                self.source(stroke);
                cairo_set_line_width(self.0, 1.);
                cairo_stroke(self.0);
            } else {
                cairo_fill(self.0);
            }
        }
    }
    fn clip(&self, rect: Rect) {
        unsafe {
            cairo_rectangle(self.0, rect.x, rect.y, rect.w, rect.h);
            cairo_clip(self.0);
        }
    }
    fn dot(&self, x: f64, y: f64, radius: f64, color: Color) {
        self.source(color);
        unsafe {
            cairo_new_sub_path(self.0);
            cairo_arc(self.0, x, y, radius, 0., TAU);
            cairo_fill(self.0);
        }
    }
    fn path(&self, points: &[(f64, f64)], width: f64, color: Color) {
        let Some((&(x, y), rest)) = points.split_first() else {
            return;
        };
        self.source(color);
        unsafe {
            cairo_move_to(self.0, x, y);
            for &(x, y) in rest {
                cairo_line_to(self.0, x, y);
            }
            if width > 0. {
                cairo_set_line_width(self.0, width);
                cairo_set_line_cap(self.0, 1);
                cairo_set_line_join(self.0, 1);
                cairo_stroke(self.0);
            } else {
                cairo_close_path(self.0);
                cairo_fill(self.0);
            }
        }
    }
    fn saved(&self, paint: impl FnOnce()) {
        unsafe {
            cairo_save(self.0);
        }
        paint();
        unsafe {
            cairo_restore(self.0);
        }
    }
}

#[derive(Clone, Copy)]
struct Type {
    face: u8,
    px: i32,
    color: Color,
    width: i32,
    lines: i32,
    centered: bool,
}
impl Type {
    fn new(face: u8, px: i32, color: Color) -> Self {
        Self {
            face,
            px,
            color,
            width: -1,
            lines: 1,
            centered: false,
        }
    }
    fn wrap(self, width: f64, lines: i32) -> Self {
        Self {
            width: width.max(1.) as i32,
            lines,
            ..self
        }
    }
    fn centered(self) -> Self {
        Self {
            centered: true,
            ..self
        }
    }
}
type Style = (u8, i32, i32, i32, bool);

struct Layout {
    ptr: Handle,
    w: i32,
    h: i32,
    word_mask: Option<Surface>,
    outline: std::cell::OnceCell<Handle>,
}

impl Layout {
    // Shape once at the layout's native size. Asking the font backend for
    // every animated transform otherwise retains large scaled glyph bitmaps.
    fn append_outline(&self, c: &Canvas, x: f64, y: f64) {
        unsafe {
            cairo_new_path(c.0);
            let path = self.outline.get_or_init(|| {
                cairo_save(c.0);
                cairo_identity_matrix(c.0);
                cairo_move_to(c.0, 0., 0.);
                pango_cairo_layout_path(c.0, self.ptr);
                let path = cairo_copy_path(c.0);
                cairo_new_path(c.0);
                cairo_restore(c.0);
                path
            });
            c.saved(|| {
                cairo_translate(c.0, x, y);
                cairo_append_path(c.0, *path);
            });
        }
    }

    fn kinetic(&self, c: &Canvas, x: f64, y: f64, color: Color) {
        self.append_outline(c, x, y);
        c.source(color);
        unsafe {
            cairo_fill(c.0);
        }
    }

    fn text(&self, c: &Canvas, x: f64, y: f64, color: Color) {
        c.source(color);
        unsafe {
            cairo_move_to(c.0, x, y);
            pango_cairo_show_layout(c.0, self.ptr);
        }
    }
}
impl Drop for Layout {
    fn drop(&mut self) {
        unsafe {
            if let Some(path) = self.outline.take() {
                cairo_path_destroy(path);
            }
            g_object_unref(self.ptr);
        }
    }
}

struct Surface(Handle);
impl Surface {
    fn image(w: i32, h: i32) -> Self {
        Self(unsafe { cairo_image_surface_create(0, w, h) })
    }
    fn blur(&self, width: usize, height: usize) {
        // Apply a separable binomial filter to the small premultiplied ARGB image.
        unsafe {
            cairo_surface_flush(self.0);
            let stride = cairo_image_surface_get_stride(self.0) as usize;
            let ptr = cairo_image_surface_get_data(self.0);
            if ptr.is_null() {
                return;
            }
            let pixels = std::slice::from_raw_parts_mut(ptr, stride * height);
            for horizontal in [true, false] {
                let src = pixels.to_vec();
                for y in 0..height {
                    for x in 0..width {
                        for ch in 0..4 {
                            let mut sum = 0u32;
                            for (i, weight) in [1, 6, 15, 20, 15, 6, 1].into_iter().enumerate() {
                                let delta = i as isize - 3;
                                let sx = if horizontal {
                                    x.saturating_add_signed(delta).min(width - 1)
                                } else {
                                    x
                                };
                                let sy = if horizontal {
                                    y
                                } else {
                                    y.saturating_add_signed(delta).min(height - 1)
                                };
                                sum += weight * u32::from(src[sy * stride + sx * 4 + ch]);
                            }
                            pixels[y * stride + x * 4 + ch] = ((sum + 32) / 64) as u8;
                        }
                    }
                }
            }
            cairo_surface_mark_dirty(self.0);
        }
    }

    fn draw(&self, paint: impl FnOnce(&Canvas)) {
        let cr = unsafe { cairo_create(self.0) };
        paint(&Canvas(cr));
        unsafe {
            cairo_destroy(cr);
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            cairo_surface_destroy(self.0);
        }
    }
}

pub struct Renderer {
    context: Handle,
    active_mode: Option<Mode>,
    fullscreen: bool,
    layouts: BTreeMap<Style, BTreeMap<String, Layout>>,
    size: (i32, i32),
    artwork: std::cell::OnceCell<Surface>,
    sleeve_texture: Option<(i32, Surface)>,
    wallpaper: Option<(Background, bool, Surface)>,
    poster_cache: Option<poster::Poster>,
    edge_glow: Option<space::Glow>,
    nebula: Option<(Surface, Surface)>,
    shutter: Option<Surface>,
    frost: Option<LiquidBackdrop>,
    liquid_art: Option<liquid::LiquidArt>,
    lyric_font: LyricFont,
    cover: Option<(String, Option<Cover>)>,
}

impl Renderer {
    pub fn new() -> Self {
        let context = unsafe { pango_font_map_create_context(pango_cairo_font_map_get_default()) };
        Self {
            context,
            active_mode: None,
            fullscreen: false,
            layouts: BTreeMap::new(),
            size: (0, 0),
            artwork: Default::default(),
            sleeve_texture: None,
            wallpaper: None,
            poster_cache: None,
            edge_glow: None,
            nebula: None,
            shutter: None,
            cover: None,
            frost: None,
            liquid_art: None,
            lyric_font: LyricFont::default(),
        }
    }

    fn layout(&mut self, text: &str, style: Type) -> &mut Layout {
        if self.layouts.len() > 48 {
            self.layouts.clear();
        }
        let layouts = self
            .layouts
            .entry((
                style.face,
                style.px,
                style.width,
                style.lines,
                style.centered,
            ))
            .or_default();
        if layouts.len() >= 64 && !layouts.contains_key(text) {
            layouts.clear();
        }
        if !layouts.contains_key(text) {
            let face = match style.face {
                11 => c"Geist,Inter,Noto Sans,Sans",
                10 => c"BBH Hegarty,Inter,Sans",
                7 => c"DejaVu Sans Mono,monospace",
                9 => c"Prompt,Inter,DejaVu Sans,Sans Heavy",
                8 => c"Inter,DejaVu Sans,Sans Bold",
                6 => c"Prompt,Inter,DejaVu Sans,Sans Heavy",
                3 => c"Prompt,Inter,DejaVu Sans,Sans Semi-Bold",
                5 => c"Gloock,DM Serif Display,Georgia,Serif Bold",
                4 => match self.lyric_font {
                    LyricFont::Default => c"Inter,Noto Sans,Sans Semi-Bold",
                    LyricFont::Perfections => c"Perfections,Inter,Noto Sans,Sans",
                    LyricFont::DirtyStain => c"Dirty Stain,Dirty Stains,Sans",
                    LyricFont::PromptBlack => c"Prompt,Sans Heavy",
                    LyricFont::NewYork => c"NewYork,New York,Serif",
                },
                2 => c"Inter,Noto Sans,Sans Semi-Bold",
                _ => c"Inter,Noto Sans,Sans",
            };
            unsafe {
                let layout = pango_layout_new(self.context);
                let font = pango_font_description_from_string(face.as_ptr());
                pango_font_description_set_absolute_size(font, f64::from(style.px) * 1024.);
                pango_layout_set_font_description(layout, font);
                pango_font_description_free(font);
                pango_layout_set_text(layout, text.as_ptr().cast(), text.len() as i32);
                pango_layout_set_auto_dir(layout, 0);
                if (style.px >= 17 && style.face == 2) || matches!(style.face, 5 | 6 | 9 | 11) {
                    let attrs = pango_attr_list_new();
                    let spacing = match style.face {
                        11 if style.px >= 30 => -0.062,
                        11 => -0.025,
                        6 => 0.025,
                        9 => 0.004,
                        5 if text.contains(char::is_whitespace) => 0.012,
                        5 => -0.025,
                        _ => -0.01,
                    };
                    let tracking = (spacing * f64::from(style.px) * 1024.).round() as i32;
                    pango_attr_list_insert(attrs, pango_attr_letter_spacing_new(tracking));
                    pango_layout_set_attributes(layout, attrs);
                    pango_attr_list_unref(attrs);
                }
                if style.centered {
                    pango_layout_set_alignment(layout, 1);
                }
                if style.width > 0 {
                    pango_layout_set_width(layout, style.width * 1024);
                    pango_layout_set_height(layout, -style.lines);
                    pango_layout_set_wrap(layout, 2);
                    pango_layout_set_ellipsize(layout, 3);
                }
                let (mut w, mut h) = (0, 0);
                pango_layout_get_pixel_size(layout, &mut w, &mut h);
                layouts.insert(
                    text.to_owned(),
                    Layout {
                        ptr: layout,
                        w,
                        h,
                        word_mask: None,
                        outline: Default::default(),
                    },
                );
            }
        }
        layouts.get_mut(text).expect("cached text layout")
    }

    fn label(&mut self, c: &Canvas, text: &str, x: f64, y: f64, style: Type) {
        self.layout(text, style).text(c, x, y, style.color);
    }

    fn centered(&mut self, c: &Canvas, text: &str, x: f64, y: f64, style: Type) {
        let layout = self.layout(text, style);
        let width = if style.centered && style.width > 0 {
            style.width
        } else {
            layout.w
        };
        layout.text(
            c,
            x - f64::from(width) / 2.,
            y - f64::from(layout.h) / 2.,
            style.color,
        );
    }

    pub fn png(&mut self, path: &CStr, width: i32, height: i32, frame: &Frame<'_>) -> bool {
        let surface = Surface::image(width, height);
        surface.draw(|canvas| {
            self.draw_chrome(canvas.0, width, height, frame);
            let geometry = Geometry::new(width, height, frame.appearance.menu_open);
            for layer in [
                MotionLayer::Trail,
                MotionLayer::Lyrics,
                MotionLayer::Progress,
                MotionLayer::Header,
            ] {
                canvas.saved(|| {
                    canvas.clip(geometry.layer(layer));
                    let bounds = geometry.allocation(layer);
                    unsafe { cairo_translate(canvas.0, f64::from(bounds.x), f64::from(bounds.y)) };
                    self.draw_motion(canvas.0, width, height, frame, layer);
                });
            }
        });
        unsafe { cairo_surface_write_to_png(surface.0, path.as_ptr()) == 0 }
    }

    fn geometry(&mut self, width: i32, height: i32, f: &Frame<'_>) -> Geometry {
        if self.active_mode != Some(f.mode) {
            self.active_mode = Some(f.mode);
            self.layouts.clear();
            self.poster_cache = None;
            self.edge_glow = None;
            self.shutter = None;
            self.nebula = None;
            self.liquid_art = None;
            self.wallpaper = None;
            self.frost = None;
            self.sleeve_texture = None;
        }
        if self.fullscreen != f.fullscreen {
            self.fullscreen = f.fullscreen;
            self.wallpaper = None;
            self.liquid_art = None;
        }
        if self.size != (width, height) {
            self.layouts.clear();
            self.frost = None;
            self.liquid_art = None;
            self.wallpaper = None;
            self.edge_glow = None;
            self.shutter = None;
            self.size = (width, height);
        }
        if self.lyric_font != f.appearance.font {
            self.lyric_font = f.appearance.font;
            self.layouts.clear();
        }
        Geometry::new(width, height, f.appearance.menu_open)
            .with_dock(f.dock_visibility)
            .with_scene(f.scene_progress)
    }

    pub fn draw_motion(
        &mut self,
        context: Handle,
        width: i32,
        height: i32,
        f: &Frame<'_>,
        layer: MotionLayer,
    ) {
        let g = self.geometry(width, height, f);
        let bounds = g.allocation(layer);
        let c = &Canvas(context);
        c.saved(|| {
            unsafe {
                cairo_translate(c.0, -f64::from(bounds.x), -f64::from(bounds.y));
            }
            let stage = if f.fullscreen && matches!(f.mode, Mode::Pop | Mode::Orbit | Mode::Aura) {
                Rect::new(0., 0., width.into(), height.into())
            } else {
                g.stage
            };
            if matches!(layer, MotionLayer::Lyrics) && f.mode != Mode::Space {
                c.clip(stage);
            }
            match layer {
                MotionLayer::Trail | MotionLayer::Lyrics => self.stage_body(
                    c,
                    stage,
                    f64::from(height),
                    f,
                    matches!(layer, MotionLayer::Trail),
                ),
                MotionLayer::Header => self.top_overlay(c, &g, f),
                MotionLayer::Progress if f.dock_visibility > 0. => {
                    let fading = f.dock_visibility < 1.;
                    if fading {
                        unsafe {
                            cairo_push_group(c.0);
                        }
                    }
                    self.footer_chrome(c, &g, f);
                    self.progress(c, &g, f);
                    if fading {
                        unsafe {
                            cairo_pop_group_to_source(c.0);
                            cairo_paint_with_alpha(c.0, f.dock_visibility);
                        }
                    }
                }
                MotionLayer::Progress => {}
            }
        });
    }

    pub fn draw_chrome(&mut self, context: Handle, width: i32, height: i32, f: &Frame<'_>) {
        let c = &Canvas(context);
        let g = self.geometry(width, height, f);
        if let Some((key, bytes)) = f.artwork {
            if self.cover.as_ref().is_none_or(|(cached, _)| cached != key) {
                self.invalidate_cover();
                self.cover = Some((key.to_owned(), Cover::decode(bytes)));
            }
        } else if self.cover.take().is_some() {
            self.invalidate_cover();
        }
        let (w, h) = (f64::from(width), f64::from(height));
        if matches!(f.mode, Mode::Space | Mode::Pop | Mode::Orbit | Mode::Aura)
            || f.appearance.background != Background::Liquid
        {
            self.liquid_art = None;
        }
        let needs_accent = f.mode == Mode::Space
            || (matches!(f.mode, Mode::Sleeve | Mode::Poster)
                && f.appearance.background == Background::Album);
        if !needs_accent {
            self.frost = None;
        }
        if needs_accent && self.frost.is_none() {
            self.frost = Some(LiquidBackdrop::new(w, h, |canvas, w, h| {
                canvas.panel(Rect::new(0., 0., w, h), 0., rgb(0x100e13), None);
                canvas.saved(|| self.paint_cover(canvas, w, h));
            }));
        }
        let accent = self.frost.as_ref().map_or(0x8592b2, |frost| frost.accent);
        if f.mode == Mode::Orbit {
            self.wallpaper = None;
            self.orbit_background(c, w, h);
        } else if f.mode == Mode::Pop {
            self.wallpaper = None;
            c.source(pop::BLUE);
            c.paint();
        } else if f.mode == Mode::Space || f.mode.aura_background(f.appearance.background) {
            let phase = if f.reduced {
                0
            } else {
                f.position / GLOW_FRAME_MS
            };
            let (gw, gh) = (space::GLOW_WIDTH, space::GLOW_HEIGHT);
            let colors = if f.mode != Mode::Space {
                space::Glow::album_colors(self.album_palette())
            } else {
                space::Glow::space_colors(accent)
            };
            let wallpaper = self
                .edge_glow
                .get_or_insert_with(space::Glow::new)
                .frame(colors, phase);
            c.saved(|| unsafe {
                cairo_scale(c.0, w / f64::from(gw), h / f64::from(gh));
                cairo_set_source_surface(c.0, wallpaper.0, 0., 0.);
                let pattern = cairo_get_source(c.0);
                cairo_pattern_set_extend(pattern, 3);
                cairo_pattern_set_filter(pattern, CAIRO_FILTER_BILINEAR);
                cairo_paint(c.0);
            });
        } else if f.appearance.background == Background::Liquid {
            self.wallpaper = None;
            let phase = if f.reduced { 0 } else { f.position };
            if self.liquid_art.is_none() {
                self.liquid_art = Some(liquid::LiquidArt::new(w, h, |canvas, w, h| {
                    self.paint_background_cover(canvas, w, h)
                }));
            }
            if let Some(art) = &mut self.liquid_art {
                art.paint(c, w, h, phase);
                if f.mode != Mode::Poster {
                    art.rim(c, Rect::new(0., 0., w, h), phase);
                }
            }
        } else {
            self.paint_wallpaper(
                c,
                width,
                height,
                f.appearance.background,
                accent,
                f.scene_progress == 0.,
            );
        }
        // Fullscreen Space composites its background and words below both overlays.
        if f.mode == Mode::Space && f.fullscreen && f.scene_progress > 0. {
            self.draw_space_stage(c, w, h, f);
        }
        if f.scene_progress < 1. && f.mode != Mode::Poster {
            self.draw_sleeve(c, &g, f);
        }
    }

    fn draw_sleeve(&mut self, c: &Canvas, g: &Geometry, f: &Frame<'_>) {
        let w = g.stage.w;
        let h = g.stage.bottom() + FOOTER_HEIGHT;
        self.control(c, g, f, Action::Artwork, |renderer, art| {
            // Use an exact thumbnail and reuse the large sleeve across small resizes.
            let (size, texture) = if matches!(renderer.cover, Some((_, Some(_)))) {
                let side = if f.scene_progress == 1. {
                    art.w.round() as i32
                } else {
                    ((w * 0.39)
                        .min((h - TITLE_BAR_HEIGHT - FOOTER_HEIGHT) * 0.76)
                        .ceil() as u32)
                        .div_ceil(128) as i32
                        * 128
                };
                if renderer
                    .sleeve_texture
                    .as_ref()
                    .is_none_or(|(cached, _)| *cached != side)
                {
                    let texture = Surface::image(side, side);
                    texture.draw(|canvas| {
                        renderer.paint_cover_filtered(
                            canvas,
                            side as f64,
                            side as f64,
                            CAIRO_FILTER_GOOD,
                        )
                    });
                    renderer.sleeve_texture = Some((side, texture));
                }
                let (side, texture) = renderer.sleeve_texture.as_ref().unwrap();
                (*side, texture)
            } else {
                (COVER_SIZE, renderer.fallback_art())
            };
            c.saved(|| unsafe {
                c.rounded(art, art.w * 0.065);
                cairo_clip(c.0);
                cairo_translate(c.0, art.x, art.y);
                cairo_scale(c.0, art.w / f64::from(size), art.h / f64::from(size));
                cairo_set_source_surface(c.0, texture.0, 0., 0.);
                cairo_pattern_set_filter(cairo_get_source(c.0), CAIRO_FILTER_BILINEAR);
                cairo_paint(c.0);
            });
            if f.hover == Some(Action::Artwork) {
                c.panel(art, art.w * 0.065, rgba(0xffffff, 0.06), Some(ACCENT));
            }
            if f.scene_progress == 0. {
                renderer.track_details(c, art, w, f);
            } else if f.scene_progress == 1. && f.mode != Mode::Space {
                let x = art.right() + 12.;
                let available = (w / 2. - x - 100.).max(100.);
                renderer.label(
                    c,
                    f.title,
                    x,
                    art.y,
                    Type::new(2, 14, CHROME_TEXT).wrap(available, 1),
                );
                renderer.label(
                    c,
                    f.artist,
                    x,
                    art.y + 19.,
                    Type::new(0, 12, MUTED).wrap(available, 1),
                );
            }
        });
    }

    fn top_overlay(&mut self, c: &Canvas, g: &Geometry, f: &Frame<'_>) {
        let w = g.stage.w;
        let top = f.header_visibility;
        if top > 0. && f.scene_progress == 1. && f.mode != Mode::Poster {
            c.saved(|| {
                unsafe {
                    cairo_translate(c.0, 0., -(1. - top) * (TITLE_BAR_HEIGHT + 48.));
                }
                self.draw_sleeve(c, g, f);
            });
        }
        if top > 0. {
            c.saved(|| {
                unsafe {
                    c.clip(Rect::new(0., 0., w, TITLE_BAR_HEIGHT));
                    cairo_translate(c.0, 0., -TITLE_BAR_HEIGHT * (1. - top));
                    if top < 1. {
                        cairo_push_group(c.0);
                    }
                }
                self.header(c, g, f);
                if top < 1. {
                    unsafe {
                        cairo_pop_group_to_source(c.0);
                        cairo_paint_with_alpha(c.0, top);
                    }
                }
            });
        }
        self.appearance_menu(c, g, f);
    }

    fn paint_wallpaper(
        &mut self,
        c: &Canvas,
        width: i32,
        height: i32,
        background: Background,
        accent: u32,
        cover_view: bool,
    ) {
        if background == Background::Midnight {
            self.wallpaper = None;
            c.source(rgb(0x100e13));
            c.paint();
            return;
        }
        if self
            .wallpaper
            .as_ref()
            .is_none_or(|(cached, cover, _)| *cached != background || *cover != cover_view)
        {
            let (w, h) = (f64::from(width), f64::from(height));
            // RGB24 keeps the fully opaque backdrop a straight blit on the CPU.
            let surface = Surface(unsafe { cairo_image_surface_create(1, width, height) });
            surface.draw(|canvas| {
                canvas.source(rgb(0x100e13));
                canvas.paint();
                match background {
                    Background::Album => {
                        canvas.source(SURFACE);
                        canvas.paint();
                        if let Some(frost) = &self.frost {
                            frost.reflect(
                                canvas,
                                Rect::new(0., 0., w, h),
                                0.,
                                if cover_view { 0.11 } else { 0.29 },
                            );
                        }
                        canvas.source(rgba(accent, 0.025));
                    }
                    Background::Artwork => {
                        canvas.saved(|| self.paint_background_cover(canvas, w, h));
                        canvas.linear(
                            (0., 0.),
                            (0., h),
                            &[
                                (0., rgba(0x000000, 0.57)),
                                (0.4, rgba(0x000000, 0.36)),
                                (1., rgba(0x000000, 0.82)),
                            ],
                        );
                    }
                    Background::Midnight | Background::Liquid => return,
                }
                canvas.paint();
            });
            self.wallpaper = Some((background, cover_view, surface));
        }
        if let Some((_, _, wallpaper)) = &self.wallpaper {
            c.saved(|| unsafe {
                cairo_set_source_surface(c.0, wallpaper.0, 0., 0.);
                cairo_paint(c.0);
            });
        }
    }

    fn album_palette(&self) -> (u32, u32) {
        self.cover
            .as_ref()
            .and_then(|(_, cover)| cover.as_ref())
            .map_or(DEFAULT_PALETTE, |cover| cover.1)
    }

    fn invalidate_cover(&mut self) {
        self.frost = None;
        self.liquid_art = None;
        self.sleeve_texture = None;
        self.wallpaper = None;
        self.edge_glow = None;
    }

    fn fallback_art(&self) -> &Surface {
        self.artwork.get_or_init(|| {
            let artwork = Surface::image(COVER_SIZE, COVER_SIZE);
            artwork.draw(|canvas| {
                let scale = f64::from(COVER_SIZE) / 440.;
                unsafe { cairo_scale(canvas.0, scale, scale) };
                artwork_render(canvas);
            });
            artwork
        })
    }

    fn paint_cover(&self, c: &Canvas, w: f64, h: f64) {
        self.paint_cover_filtered(c, w, h, CAIRO_FILTER_BEST);
    }

    // Compose once per cover/size, before the wallpaper or glass layer is cached.
    fn paint_background_cover(&self, c: &Canvas, w: f64, h: f64) {
        if !self.fullscreen {
            self.paint_cover_filtered(c, w, h, CAIRO_FILTER_BILINEAR);
            return;
        }
        let (iw, ih) = self.cover_dimensions();
        let scale = (w / iw).min(h / ih);
        let (aw, ah) = (iw * scale, ih * scale);
        let (x, y) = ((w - aw) / 2., (h - ah) / 2.);
        if x.max(y) < 1. {
            self.paint_cover_filtered(c, w, h, CAIRO_FILTER_BILINEAR);
            return;
        }
        // The side fill needs only broad colors. Feather the join along the
        // short axis of the artwork, leaving the center at display resolution.
        let fill = Surface::image(32, 32);
        self.set_cover_source(c);
        // Reuse the same pixbuf conversion for the soft edges and sharp center.
        let source = unsafe { cairo_get_source(c.0) };
        fill.draw(|g| unsafe {
            cairo_scale(g.0, 32. / iw, 32. / ih);
            cairo_set_source(g.0, source);
            cairo_pattern_set_filter(source, CAIRO_FILTER_BILINEAR);
            g.paint();
        });
        fill.blur(32, 32);
        fill.blur(32, 32);
        c.saved(|| unsafe {
            cairo_scale(c.0, w / 32., h / 32.);
            cairo_set_source_surface(c.0, fill.0, 0., 0.);
            cairo_pattern_set_extend(cairo_get_source(c.0), 3);
            cairo_pattern_set_filter(cairo_get_source(c.0), CAIRO_FILTER_BILINEAR);
            c.paint();
        });
        c.saved(|| unsafe {
            cairo_translate(c.0, x, y);
            cairo_scale(c.0, scale, scale);
            cairo_rectangle(c.0, 0., 0., iw, ih);
            cairo_clip(c.0);
            cairo_set_source(c.0, source);
            cairo_pattern_set_extend(source, 3);
            let (dx, dy) = if x > y { (iw, 0.) } else { (0., ih) };
            let mask = cairo_pattern_create_linear(0., 0., dx, dy);
            for (offset, alpha) in [
                (0., 0.),
                (0.04, 0.5),
                (0.11, 1.),
                (0.89, 1.),
                (0.96, 0.5),
                (1., 0.),
            ] {
                cairo_pattern_add_color_stop_rgba(mask, offset, 0., 0., 0., alpha);
            }
            cairo_mask(c.0, mask);
            cairo_pattern_destroy(mask);
        });
    }

    fn set_cover_source(&self, c: &Canvas) {
        unsafe {
            if let Some((_, Some(cover))) = &self.cover {
                gdk_cairo_set_source_pixbuf(c.0, cover.0, 0., 0.);
            } else {
                cairo_set_source_surface(c.0, self.fallback_art().0, 0., 0.);
            }
        }
    }

    fn cover_dimensions(&self) -> (f64, f64) {
        match &self.cover {
            Some((_, Some(cover))) => unsafe {
                (
                    f64::from(gdk_pixbuf_get_width(cover.0)),
                    f64::from(gdk_pixbuf_get_height(cover.0)),
                )
            },
            _ => (f64::from(COVER_SIZE), f64::from(COVER_SIZE)),
        }
    }

    fn paint_cover_filtered(&self, c: &Canvas, w: f64, h: f64, filter: i32) {
        let (iw, ih) = self.cover_dimensions();
        let scale = (w / iw).max(h / ih);
        unsafe {
            cairo_translate(c.0, (w - iw * scale) / 2., (h - ih * scale) / 2.);
            cairo_scale(c.0, scale, scale);
            self.set_cover_source(c);
            cairo_pattern_set_filter(cairo_get_source(c.0), filter);
            cairo_paint(c.0);
        }
    }

    fn control(
        &mut self,
        c: &Canvas,
        g: &Geometry,
        f: &Frame<'_>,
        action: Action,
        draw: impl FnOnce(&mut Self, Rect),
    ) {
        let rect = g.rect(action);
        c.saved(|| {
            if f.pressed == Some(action) && f.hover == Some(action) && !f.reduced {
                let y = rect.y + rect.h / 2.;
                unsafe {
                    cairo_translate(c.0, rect.mid(), y);
                    cairo_scale(c.0, 0.95, 0.95);
                    cairo_translate(c.0, -rect.mid(), -y);
                }
            }
            draw(self, rect);
        });
        if f.focus == Some(action) {
            c.rounded(
                Rect::new(rect.x - 1., rect.y - 1., rect.w + 2., rect.h + 2.),
                2.,
            );
            c.source(FOCUS);
            unsafe {
                cairo_set_line_width(c.0, 2.);
                cairo_stroke(c.0);
            }
        }
    }

    fn track_details(&mut self, c: &Canvas, art: Rect, w: f64, f: &Frame<'_>) {
        let x = art.right() + w * 0.065;
        let width = w - x - w * 0.06;
        let size = (w * 0.062).clamp(36., 86.) as i32;
        let mut title = Type::new(11, size, CHROME_TEXT).wrap(width, 2);
        // Fit multi-line titles within the available height.
        while self.layout(f.title, title).h as f64 > art.h * 0.44 && title.px > 28 {
            title.px -= 3;
        }
        let height = self.layout(f.title, title).h as f64;
        let middle = art.y + art.h / 2.;
        let y = middle - height / 2. - 14.;
        waveform(c, x + 8., y - 20., WHITE);
        let tag = if f.playing {
            "Now playing"
        } else if f.duration > 0 {
            "Paused"
        } else {
            "Standby"
        };
        self.label(c, tag, x + 26., y - 30., Type::new(11, 14, CHROME_TEXT));
        self.label(c, f.title, x - 2., y, title);
        self.label(
            c,
            f.artist,
            x,
            y + height + 4.,
            Type::new(11, (w * 0.026).clamp(18., 32.) as i32, MUTED).wrap(width, 1),
        );
        let caption = if f.timeline.is_none() && !f.message.is_empty() {
            f.message
        } else if !f.album.is_empty() {
            f.album
        } else {
            f.source
        };
        self.label(
            c,
            caption,
            x,
            y + height + 49.,
            Type::new(11, 15, QUIET).wrap(width, 2),
        );
    }

    fn header(&mut self, c: &Canvas, g: &Geometry, f: &Frame<'_>) {
        let w = g.stage.w;
        c.saved(|| {
            let scale = notch_scale(f.header_visibility);
            let edge = TITLE_BAR_HEIGHT * (1. - f.header_visibility);
            unsafe {
                cairo_translate(c.0, w * (1. - scale) / 2., 0.);
                cairo_scale(c.0, scale, 1.);
            }
            let left = g.rect(Action::Sleeve).x - 14.;
            let right = w - left;
            // Tangent shoulders join the notch to the window edge.
            unsafe {
                cairo_move_to(c.0, left - 24., edge - 0.5);
                cairo_curve_to(c.0, left + 10., edge, left - 12., 55., left + 30., 55.);
                cairo_line_to(c.0, right - 30., 55.);
                cairo_curve_to(
                    c.0,
                    right + 12.,
                    55.,
                    right - 10.,
                    edge,
                    right + 24.,
                    edge - 0.5,
                );
                c.source(rgb(0x000000));
                cairo_fill_preserve(c.0);
                c.source(rgba(0xffffff, 0.19));
                cairo_set_line_width(c.0, 1.);
                cairo_stroke(c.0);
            }
            let index = f.tab_position.floor() as usize;
            let current = g.rect(TABS[index].1);
            let next = g.rect(TABS[(index + 1).min(TABS.len() - 1)].1);
            let t = f.tab_position.fract();
            let pill = Rect::new(
                current.x + (next.x - current.x) * t,
                11.,
                current.w + (next.w - current.w) * t,
                32.,
            );
            c.panel(pill, 16., WHITE, None);
            for (_, action, label) in TABS {
                self.control(c, g, f, action, |renderer, rect| {
                    let color = if f.hover == Some(action) {
                        WHITE
                    } else {
                        MUTED
                    };
                    renderer.centered(c, label, rect.mid(), 27., Type::new(11, 13, color));
                    if rect.x < pill.right() && rect.right() > pill.x {
                        c.saved(|| {
                            c.rounded(pill, 16.);
                            unsafe {
                                cairo_clip(c.0);
                            }
                            renderer.centered(
                                c,
                                label,
                                rect.mid(),
                                27.,
                                Type::new(11, 13, SURFACE),
                            );
                        });
                    }
                });
            }
        });
        for (action, symbol) in [
            (Action::Open, "open"),
            (Action::Menu, "settings"),
            (Action::Minimize, "minimize"),
            (
                Action::Fullscreen,
                if f.fullscreen {
                    "restore"
                } else {
                    "fullscreen"
                },
            ),
            (Action::Close, "close"),
        ] {
            self.control(c, g, f, action, |_, r| {
                let active =
                    f.hover == Some(action) || (action == Action::Menu && f.appearance.menu_open);
                let color = if active { MUTED } else { WHITE };
                let x = r.mid();
                match action {
                    Action::Menu => {
                        for (i, dx) in [-4., 4., -2.].into_iter().enumerate() {
                            let y = 22. + i as f64 * 6.;
                            c.path(&[(x - 8., y), (x + 8., y)], 1.4, color);
                            c.dot(x + dx, y, 2.4, color);
                        }
                    }
                    Action::Open => c.path(
                        &[
                            (x - 8., 34.),
                            (x - 8., 21.),
                            (x - 2., 21.),
                            (x + 1., 24.),
                            (x + 8., 24.),
                            (x + 8., 34.),
                            (x - 8., 34.),
                        ],
                        1.6,
                        color,
                    ),
                    _ => icon(c, symbol, x, 28., color),
                }
            });
        }
    }

    fn appearance_menu(&mut self, c: &Canvas, g: &Geometry, f: &Frame<'_>) {
        let Some(rect) = g.menu else { return };
        c.panel(rect, 20., rgb(0x111111), Some(rgba(0xffffff, 0.17)));
        let mut y = rect.y + 12.;
        for (heading, options) in MENU_GROUPS {
            self.label(
                c,
                &heading.to_uppercase(),
                rect.x + 20.,
                y,
                Type::new(11, 12, QUIET),
            );
            y += 26. + options.len() as f64 * MENU_ROW_HEIGHT;
        }
        for (action, label, row) in g.menu_rows() {
            let label = if f.mode == Mode::Constellation
                && action == Action::Background(Background::Album)
            {
                "Aura glow"
            } else {
                label
            };
            let selected = match action {
                Action::Background(choice) => choice == f.appearance.background,
                Action::Font(choice) => choice == f.appearance.font,
                _ => false,
            };
            let focused = f.focus == Some(action);
            if focused || f.hover == Some(action) {
                c.panel(row, 12., rgba(0xffffff, 0.07), focused.then_some(FOCUS));
            }
            let color = if selected { ACCENT } else { CHROME_TEXT };
            self.label(c, label, row.x + 12., row.y + 6., Type::new(11, 14, color));
            if selected {
                let x = row.right() - 18.;
                let y = row.y + row.h / 2.;
                c.path(
                    &[(x - 5., y), (x - 1., y + 4.), (x + 5., y - 3.)],
                    1.7,
                    color,
                );
            }
        }
    }

    fn draw_space_stage(&mut self, c: &Canvas, w: f64, h: f64, f: &Frame<'_>) {
        self.space_scene(c, Rect::new(0., 0., w, h), f);
    }

    fn stage_body(
        &mut self,
        c: &Canvas,
        rect: Rect,
        window_height: f64,
        f: &Frame<'_>,
        trail: bool,
    ) {
        if f.mode == Mode::Sleeve {
            return;
        }
        if matches!(f.mode, Mode::Pop | Mode::Orbit | Mode::Aura) && (trail || f.timeline.is_some())
        {
            if !trail && f.scene_progress > 0. {
                if f.mode == Mode::Orbit {
                    self.orbit(c, rect, f);
                } else if f.mode == Mode::Aura {
                    self.aura(c, rect, f);
                } else {
                    self.pop(c, rect, f);
                }
            }
            return;
        }
        if f.mode == Mode::Poster && (trail || f.timeline.is_some()) {
            if !trail && f.scene_progress > 0. {
                self.poster(c, rect, f);
            }
            return;
        }
        if f.mode == Mode::Space && f.scene_progress > 0. && !trail {
            if !f.fullscreen {
                self.draw_space_stage(c, rect.w, window_height, f);
            }
            if f.timeline.is_some() {
                return;
            }
        }
        if trail && (f.scene_progress <= 0. || f.timeline.is_none() || f.mode == Mode::Space) {
            return;
        }
        if f.scene_progress <= 0. {
            return;
        }
        let immersive = f.fullscreen;
        let width = if immersive {
            rect.w * 0.70
        } else {
            (rect.w - 64.).min(980.)
        };
        let x = rect.mid() - width / 2.;
        let mut top = rect.y + 16.;
        let mut bottom = rect.bottom() - 16.;
        if immersive {
            top = top.max(window_height * 0.15);
            bottom = bottom.min(window_height * 0.85);
        }
        let body = Rect::new(x, top, width, bottom - top);
        let y = rect.y + rect.h / 2.;
        let alpha = ((f.scene_progress - 0.18) / 0.82).clamp(0., 1.);
        if alpha <= 0. {
            return;
        }
        c.saved(|| {
            c.clip(body);
            if alpha < 1. {
                unsafe { cairo_push_group(c.0) };
            }
            if let Some(timeline) = f.timeline {
                self.constellation(c, timeline, f, body, trail);
            } else {
                let font = if width < 550. { 34 } else { 40 };
                let headline = Type::new(2, font, INK).wrap(width, 2).centered();
                let headline_height = f64::from(self.layout(f.message, headline).h);
                let title_y = y - headline_height / 2.;
                let mark = Rect::new(rect.mid() - 22., (title_y - 62.).max(body.y), 44., 44.);
                c.panel(mark, 22., rgba(0xd2d2d7, 0.14), None);
                waveform(c, mark.mid(), mark.y + mark.h / 2., ACCENT);
                self.label(c, f.message, x, title_y, headline);
                let help = if f.message == "Waiting for playback" {
                    "Play a song in your desktop player to sync lyrics."
                } else if f.live {
                    "Open an LRC file to use your own timing."
                } else {
                    "Open an LRC file to load timed lyrics."
                };
                self.label(
                    c,
                    help,
                    x,
                    title_y + headline_height + 9.,
                    Type::new(0, 17, MUTED).wrap(width, 2).centered(),
                );
            }
            if alpha < 1. {
                unsafe {
                    cairo_pop_group_to_source(c.0);
                    cairo_paint_with_alpha(c.0, alpha);
                }
            }
        });
        if !trail
            && f.timeline.is_some()
            && let Some(notice) = f.notice
        {
            self.label(
                c,
                notice,
                x,
                rect.bottom() - 27.,
                Type::new(0, 12, rgba(0xffffff, alpha))
                    .wrap(width, 1)
                    .centered(),
            );
        }
    }

    fn footer_chrome(&mut self, c: &Canvas, g: &Geometry, f: &Frame<'_>) {
        if f.mode != Mode::Sleeve || f.appearance.background != Background::Album {
            c.linear(
                (0., g.footer.y),
                (0., g.footer.bottom()),
                &[(0., rgba(0, 0.)), (1., rgba(0, 0.78))],
            );
            c.paint();
        }
        for (action, symbol, enabled) in [
            (Action::Prev, "prev", f.previous),
            (
                Action::Toggle,
                if f.playing { "pause" } else { "play" },
                f.toggle,
            ),
            (Action::Next, "next", f.next),
        ] {
            self.control(c, g, f, action, |_, control| {
                let hovered = f.hover == Some(action) && enabled;
                let color = if action == Action::Toggle {
                    let fill = if !enabled {
                        rgb(0x666666)
                    } else if hovered {
                        MUTED
                    } else {
                        WHITE
                    };
                    c.panel(control, 27., fill, None);
                    SURFACE
                } else if !enabled {
                    rgba(0xffffff, 0.28)
                } else if hovered {
                    WHITE
                } else {
                    MUTED
                };
                c.saved(|| unsafe {
                    cairo_translate(c.0, control.mid(), control.y + control.h / 2.);
                    cairo_scale(c.0, 1.35, 1.35);
                    icon(c, symbol, 0., 0., color);
                });
            });
        }
    }

    fn progress(&mut self, c: &Canvas, g: &Geometry, f: &Frame<'_>) {
        let track = g.rect(Action::Seek);
        let y = track.y + track.h / 2.;
        let time = Type::new(11, 13, CHROME_TEXT);
        let elapsed = formatted_time(f.position);
        let elapsed_width = f64::from(self.layout(&elapsed, time).w);
        self.label(c, &elapsed, track.x - elapsed_width - 12., y - 8., time);
        let total = if f.duration == 0 {
            "–:––".into()
        } else {
            formatted_time(f.duration)
        };
        self.label(c, &total, track.right() + 12., y - 8., time);
        let hovered = (f.hover == Some(Action::Seek) || f.pressed == Some(Action::Seek)) && f.seek;
        let thickness = if hovered { 4. } else { 2. };
        let bar = Rect::new(track.x, y - thickness / 2., track.w, thickness);
        c.panel(bar, 0., rgba(0xffffff, 0.24), None);
        if f.duration > 0 {
            let fill = track.w * (f.position as f64 / f.duration as f64).clamp(0., 1.);
            if fill > 0. {
                c.panel(Rect::new(bar.x, bar.y, fill, thickness), 0., ACCENT, None);
            }
            c.dot(track.x + fill, y, if hovered { 6. } else { 4. }, WHITE);
        }
        if f.focus == Some(Action::Seek) {
            c.rounded(Rect::new(track.x - 8., y - 10., track.w + 16., 20.), 10.);
            c.source(FOCUS);
            unsafe {
                cairo_set_line_width(c.0, 2.);
                cairo_stroke(c.0);
            }
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.layouts.clear();
        unsafe {
            g_object_unref(self.context);
        }
    }
}

fn formatted_time(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

fn waveform(c: &Canvas, x: f64, y: f64, color: Color) {
    for (i, height) in [6., 11., 16., 9., 5.].into_iter().enumerate() {
        let x = x + (i as f64 - 2.) * 3.4;
        c.path(&[(x, y - height / 2.), (x, y + height / 2.)], 1.6, color);
    }
}

fn icon(c: &Canvas, symbol: &str, x: f64, y: f64, color: Color) {
    let stroke = |points: &[(f64, f64)]| c.path(points, 1.6, color);
    match symbol {
        "play" => c.path(
            &[(x - 4., y - 7.), (x + 8., y), (x - 4., y + 7.)],
            0.,
            color,
        ),
        "pause" => {
            for dx in [-4., 4.] {
                c.panel(Rect::new(x + dx - 1.4, y - 6.3, 2.8, 12.6), 1., color, None);
            }
        }
        "prev" | "next" => {
            let d = if symbol == "prev" { -1. } else { 1. };
            c.path(
                &[(x - 6. * d, y - 6.), (x + 4. * d, y), (x - 6. * d, y + 6.)],
                0.,
                color,
            );
            c.panel(
                Rect::new(x + 5. * d - 1., y - 6., 2., 12.),
                0.8,
                color,
                None,
            );
        }
        "fullscreen" | "restore" => {
            for (dx, dy) in [(-1., -1.), (-1., 1.), (1., -1.), (1., 1.)] {
                let (outer, inner) = if symbol == "fullscreen" {
                    (6., 2.)
                } else {
                    (2., 6.)
                };
                stroke(&[
                    (x + inner * dx, y + outer * dy),
                    (x + outer * dx, y + outer * dy),
                    (x + outer * dx, y + inner * dy),
                ]);
            }
        }
        "minimize" => stroke(&[(x - 4., y + 2.), (x + 4., y + 2.)]),
        "close" => {
            stroke(&[(x - 4., y - 4.), (x + 4., y + 4.)]);
            stroke(&[(x - 4., y + 4.), (x + 4., y - 4.)]);
        }
        _ => {}
    }
}

fn artwork_render(c: &Canvas) {
    // A monochrome sleeve with a twisted stack of elliptical grooves.
    c.source(rgb(0xeeeeee));
    c.paint();
    c.saved(|| unsafe {
        cairo_translate(c.0, 220., 220.);
        cairo_rotate(c.0, -0.68);
        for i in 0..96 {
            let t = i as f64 / 95.;
            c.saved(|| {
                cairo_translate(c.0, (t - 0.5) * 245., (t * TAU).sin() * 35.);
                cairo_rotate(c.0, 0.74 * (t * TAU).cos());
                cairo_scale(c.0, 0.44, 1.);
                cairo_arc(c.0, 0., 0., 120. + 26. * (t * TAU).cos(), 0., TAU);
                c.source(rgb(0x090909));
                cairo_fill_preserve(c.0);
                c.source(rgb(0xdadada));
                cairo_set_line_width(c.0, 1.1);
                cairo_stroke(c.0);
            });
        }
    });
}

#[cfg(test)]
mod player_tests {
    use super::*;

    #[test]
    fn artwork_size_limits() {
        assert!(allowed_size(4096, 4096));
        assert!(!allowed_size(4097, 4096));
        assert!(!allowed_size(i32::MAX, i32::MAX));
        assert!(!allowed_size(0, 1));
        let mut ppm = b"P6\n4096 2\n255\n".to_vec();
        ppm.resize(ppm.len() + 4096 * 2 * 3, 128);
        let cover = Cover::decode(&ppm).unwrap();
        assert_eq!(unsafe { gdk_pixbuf_get_width(cover.0) }, 2048);
    }

    #[test]
    fn switching_styles_drops_inactive_render_buffers() {
        let mut renderer = Renderer::new();
        let mut state = crate::State::new(false);
        state.online = Some(Timeline::demo());
        let screen = Surface::image(740, 540);
        for mode in [
            Mode::Poster,
            Mode::Space,
            Mode::Orbit,
            Mode::Aura,
            Mode::Constellation,
            Mode::Pop,
            Mode::Sleeve,
        ] {
            state.show_scene(mode, state.clock.anchor);
            state.scene_from = f64::from(mode.immersive());
            let mut f = state.frame(state.clock.anchor, true);
            f.position = 510;
            screen.draw(|c| {
                renderer.draw_chrome(c.0, 740, 540, &f);
                renderer.draw_motion(c.0, 740, 540, &f, MotionLayer::Lyrics);
            });
            assert_eq!(
                renderer.edge_glow.is_some(),
                matches!(mode, Mode::Space | Mode::Aura | Mode::Constellation)
            );
            assert_eq!(renderer.shutter.is_some(), mode == Mode::Space);
            assert_eq!(renderer.nebula.is_some(), mode == Mode::Orbit);
            assert_eq!(renderer.poster_cache.is_some(), mode == Mode::Poster);
            assert_eq!(renderer.liquid_art.is_some(), mode == Mode::Poster);
            assert_eq!(renderer.wallpaper.is_some(), mode == Mode::Sleeve);
        }
    }

    #[test]
    fn revealing_overlays_keeps_fullscreen_scene_pixels_fixed() {
        let mut state = crate::State::new(false);
        state.online = Some(Timeline::demo());
        let mut renderer = Renderer::new();
        for (mode, _, name) in TABS {
            state.show_scene(mode, state.clock.anchor);
            state.scene_from = f64::from(mode.immersive());
            let mut frame = state.frame(state.clock.anchor, true);
            frame.position = 19400;
            let mut scene = |top, bottom| {
                frame.header_visibility = top;
                frame.dock_visibility = bottom;
                let screen = Surface::image(740, 540);
                screen.draw(|c| {
                    renderer.draw_chrome(c.0, 740, 540, &frame);
                    renderer.draw_motion(c.0, 740, 540, &frame, MotionLayer::Lyrics);
                });
                unsafe {
                    cairo_surface_flush(screen.0);
                    let size = cairo_image_surface_get_stride(screen.0) as usize * 540;
                    std::slice::from_raw_parts(cairo_image_surface_get_data(screen.0), size)
                        .to_vec()
                }
            };
            let hidden = scene(0., 0.);
            assert!(scene(1., 1.) == hidden, "{name} changed behind controls");
            assert!(scene(0.4, 0.7) == hidden, "{name} shifted mid-transition");
        }
    }

    #[test]
    fn transport_targets_stay_fixed_and_poster_has_no_thumbnail_target() {
        for visibility in [0.01, 0.5, 1.] {
            let g = Geometry::new(740, 540, false)
                .with_scene(1.)
                .for_mode(Mode::Poster)
                .with_dock(visibility);
            assert_eq!(g.hit(40., 80.), None);
            assert_eq!(g.hit(301., 455.), Some(Action::Prev));
            assert_eq!(g.hit(370., 455.), Some(Action::Toggle));
            assert_eq!(g.hit(439., 455.), Some(Action::Next));
        }
    }

    #[test]
    fn aura_renders_motion_and_a_static_reduced_frame() {
        let mut renderer = Renderer::new();
        let mut state = crate::State::new(false);
        state.mode = Mode::Aura;
        state.scene_from = 1.;
        state.online = Some(Timeline::demo());
        let mut frame = state.frame(state.clock.anchor, true);
        frame.dock_visibility = 0.;
        let mut render = |position, reduced| {
            frame.position = position;
            frame.reduced = reduced;
            let surface = Surface::image(740, 540);
            surface.draw(|c| renderer.draw_motion(c.0, 740, 540, &frame, MotionLayer::Lyrics));
            unsafe {
                cairo_surface_flush(surface.0);
                let bytes = cairo_image_surface_get_stride(surface.0) as usize * 540;
                std::slice::from_raw_parts(cairo_image_surface_get_data(surface.0), bytes).to_vec()
            }
        };
        let mid = render(715, false);
        assert!(mid.iter().any(|&v| v > 0));
        assert!(mid != render(900, false));
        assert!(render(715, true) == render(900, true));
    }

    #[test]
    fn constellation_has_no_clock_before_the_first_cue() {
        let mut state = crate::State::new(true);
        state.mode = Mode::Constellation;
        state.scene_from = 1.;
        state.online = Some(Timeline::new(
            vec![crate::timeline::Line::new(
                1000,
                2000,
                "later".into(),
                vec![],
            )],
            2000,
        ));
        let mut renderer = Renderer::new();
        let screen = Surface::image(740, 540);
        for fullscreen in [false, true] {
            let frame = state.frame(state.clock.anchor, fullscreen);
            screen.draw(|c| renderer.draw_motion(c.0, 740, 540, &frame, MotionLayer::Trail));
            unsafe {
                cairo_surface_flush(screen.0);
                let pixels = cairo_image_surface_get_data(screen.0).cast::<u32>();
                assert!(!pixels.is_null());
                assert!(
                    std::slice::from_raw_parts(pixels, 740 * 540)
                        .iter()
                        .all(|p| *p == 0)
                );
            }
        }
    }

    #[test]
    fn fullscreen_art_keeps_top_and_bottom_and_reuses_wallpaper() {
        let mut state = crate::State::new(true);
        state.mode = Mode::Constellation;
        state.scene_from = 1.;
        state.appearance.background = Background::Artwork;
        let mut frame = state.frame(state.clock.anchor, true);
        frame.dock_visibility = 0.;
        frame.header_visibility = 0.;
        frame.artwork = Some((
            "bands",
            b"P6\n1 3\n255\n\xff\x00\x00\x00\xff\x00\x00\x00\xff",
        ));
        let mut renderer = Renderer::new();
        let screen = Surface::image(960, 540);
        screen.draw(|c| renderer.draw_chrome(c.0, 960, 540, &frame));
        assert!(renderer.sleeve_texture.is_none());
        let cached = renderer.wallpaper.as_ref().unwrap().2.0;
        frame.position = 500;
        screen.draw(|c| renderer.draw_chrome(c.0, 960, 540, &frame));
        assert_eq!(cached, renderer.wallpaper.as_ref().unwrap().2.0);
        unsafe {
            cairo_surface_flush(screen.0);
            let data = cairo_image_surface_get_data(screen.0).cast::<u32>();
            assert!(!data.is_null());
            let top = *data.add(30 * 960 + 480);
            let bottom = *data.add(510 * 960 + 480);
            assert!((top >> 16 & 255) > 80 && (bottom & 255) > 40);
        }
    }

    #[test]
    fn fullscreen_space_paints_words_with_or_without_the_dock() {
        let mut renderer = Renderer::new();
        let mut state = crate::State::new(false);
        state.mode = Mode::Space;
        state.scene_from = 1.;
        state.online = Some(Timeline::new(
            vec![crate::timeline::Line::new(
                0,
                3000,
                "visible".into(),
                vec![(0, 0, "visible".into())],
            )],
            3000,
        ));
        let mut frame = state.frame(state.clock.anchor, true);
        frame.position = 800;
        for (width, height, dock, reduced) in [
            (1160, 750, 1., false),
            (1920, 1080, 0., false),
            (1920, 1080, 0.5, true),
            (740, 540, 0., true),
        ] {
            frame.dock_visibility = dock;
            frame.reduced = reduced;
            let surface = Surface::image(width, height);
            surface.draw(|c| renderer.draw_chrome(c.0, width, height, &frame));
            // Stars alone cannot fill this much of the center with white ink.
            let bright = unsafe {
                cairo_surface_flush(surface.0);
                let data = cairo_image_surface_get_data(surface.0);
                assert!(!data.is_null());
                let stride = cairo_image_surface_get_stride(surface.0) as usize;
                let pixels = std::slice::from_raw_parts(data, stride * height as usize);
                pixels
                    .chunks_exact(stride)
                    .skip(height as usize * 2 / 5)
                    .take(height as usize / 3)
                    .flat_map(|row| {
                        row.as_chunks::<4>()
                            .0
                            .iter()
                            .skip(width as usize / 4)
                            .take(width as usize / 2)
                    })
                    .filter(|px| px[..3].iter().all(|&v| v > 220))
                    .count()
            };
            assert!(
                bright > 500,
                "{width}x{height}, dock {dock}, bright pixels {bright}"
            );
        }
    }

    #[test]
    fn liquid_uses_current_art_and_releases_cache_when_disabled() {
        let mut state = crate::State::new(true);
        state.mode = Mode::Poster;
        state.scene_from = 1.;
        state.appearance.background = Background::Liquid;
        let mut f = state.frame(state.clock.anchor, true);
        let mut renderer = Renderer::new();
        let screen = Surface::image(740, 540);
        let mut center = |frame: &Frame<'_>| {
            screen.draw(|c| renderer.draw_chrome(c.0, 740, 540, frame));
            unsafe {
                cairo_surface_flush(screen.0);
                let pixels = cairo_image_surface_get_data(screen.0).cast::<u32>();
                assert!(!pixels.is_null());
                *pixels.add(270 * 740 + 370)
            }
        };
        f.artwork = Some(("red", b"P6\n1 1\n255\n\xff\x00\x00"));
        let red = center(&f);
        f.artwork = Some(("blue", b"P6\n1 1\n255\n\x00\x00\xff"));
        let blue = center(&f);
        assert!((red >> 16 & 255) > (red & 255) + 50);
        assert!((blue & 255) > (blue >> 16 & 255) + 50);
        f.appearance.background = Background::Midnight;
        center(&f);
        assert!(renderer.liquid_art.is_none());
    }

    #[test]
    fn transport_and_seek_hit_regions_follow_dock() {
        for (w, h) in [(740, 540), (1160, 750), (1920, 1080)] {
            for (scene, visibility) in [(0., 0.), (0., 1.), (1., 1.), (1., 0.5)] {
                let g = Geometry::new(w, h, false)
                    .with_dock(visibility)
                    .with_scene(scene);
                for action in [Action::Prev, Action::Toggle, Action::Next, Action::Seek] {
                    let r = g.rect(action);
                    assert_eq!(g.hit(r.mid(), r.y + r.h / 2.), Some(action));
                }
                let seek = g.rect(Action::Seek);
                assert!(seek.w > 200.);
                assert_eq!(g.seek_fraction(seek.x - 1.), 0.);
                assert_eq!(g.seek_fraction(seek.mid()), 0.5);
                assert_eq!(g.seek_fraction(seek.right() + 1.), 1.);
                assert!(seek.y >= g.layer(MotionLayer::Progress).y);
            }
        }
    }

    #[test]
    fn fullscreen_edges_hide_independently() {
        let geometry = |top, bottom| {
            Geometry::new(1160, 750, false)
                .with_scene(1.)
                .with_header(top, 1.)
                .with_dock(bottom)
        };
        for (top, bottom) in [(0., 0.), (0., 1.), (1., 0.), (1., 1.)] {
            let g = geometry(top, bottom);
            assert_eq!(g.hit(590., 27.), (top > 0.).then_some(Action::Space));
            assert_eq!(g.hit(40., 80.), (top > 0.).then_some(Action::Artwork));
            assert_eq!(g.hit(580., 665.), (bottom > 0.).then_some(Action::Toggle));
        }
    }

    #[test]
    fn top_bar_targets_are_separate_and_thumbnail_clears_lyrics() {
        for w in [740, 899, 900, 1160, 1920] {
            let g = Geometry::new(w, 540, false).with_scene(1.);
            for (action, rect) in g.controls.iter().take(12) {
                assert_eq!(g.hit(rect.x + 1., rect.y + 1.), Some(*action));
                assert_eq!(g.hit(rect.right() - 1., rect.bottom() - 1.), Some(*action));
            }
            assert!(g.rect(Action::Artwork).bottom() < g.stage.y + g.stage.h * 0.10);
        }
    }

    #[test]
    fn menu_stays_on_screen_at_minimum_size() {
        let g = Geometry::new(740, 540, true).with_scene(0.);
        for (action, _, r) in g.menu_rows() {
            assert!(r.bottom() <= 540.);
            assert_eq!(g.hit(r.mid(), r.y + r.h / 2.), Some(action));
        }
    }
}
