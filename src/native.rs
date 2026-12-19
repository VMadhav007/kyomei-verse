//! Small native ABI surface for the native GTK window and Cairo/Pango drawing.
use std::ffi::{c_char, c_double, c_int, c_uint, c_void};

pub type Handle = *mut c_void;
pub type DrawFn = extern "C" fn(Handle, Handle, c_int, c_int, Handle);
pub type SourceFn = extern "C" fn(Handle) -> c_int;
pub type DestroyFn = extern "C" fn(Handle);

#[cfg(unix)]
#[link(name = "libfontconfig.so.1", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    pub fn FcConfigGetCurrent() -> Handle;
    pub fn FcConfigAppFontAddFile(config: Handle, file: *const u8) -> c_int;
}

#[repr(C)]
pub struct Allocation {
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
}

#[cfg_attr(
    unix,
    link(name = "libgtk-4.so.1", kind = "dylib", modifiers = "+verbatim")
)]
#[cfg_attr(windows, link(name = "gtk-4"))]
unsafe extern "C" {
    pub fn gtk_init_check() -> c_int;
    pub fn gtk_window_new() -> Handle;
    pub fn gtk_window_set_title(window: Handle, title: *const c_char);
    pub fn gtk_window_set_default_size(window: Handle, width: c_int, height: c_int);
    pub fn gtk_window_set_child(window: Handle, child: Handle);
    pub fn gtk_window_present(window: Handle);
    pub fn gtk_window_close(window: Handle);
    pub fn gtk_window_is_fullscreen(window: Handle) -> c_int;
    pub fn gtk_window_fullscreen(window: Handle);
    pub fn gtk_window_unfullscreen(window: Handle);
    pub fn gtk_window_minimize(window: Handle);
    pub fn gtk_window_set_decorated(window: Handle, decorated: c_int);
    pub fn gtk_overlay_new() -> Handle;
    pub fn gtk_overlay_set_child(overlay: Handle, child: Handle);
    pub fn gtk_overlay_add_overlay(overlay: Handle, child: Handle);
    pub fn gtk_widget_set_can_target(widget: Handle, can_target: c_int);
    pub fn gtk_drawing_area_new() -> Handle;
    pub fn gtk_drawing_area_set_draw_func(
        area: Handle,
        draw: DrawFn,
        data: Handle,
        destroy: Option<DestroyFn>,
    );
    pub fn gtk_widget_set_size_request(widget: Handle, width: c_int, height: c_int);
    pub fn gtk_widget_add_controller(widget: Handle, controller: Handle);
    pub fn gtk_widget_add_tick_callback(
        widget: Handle,
        callback: extern "C" fn(Handle, Handle, Handle) -> c_int,
        data: Handle,
        destroy: Option<DestroyFn>,
    ) -> c_uint;
    pub fn gtk_widget_remove_tick_callback(widget: Handle, id: c_uint);
    pub fn gtk_widget_queue_allocate(widget: Handle);
    pub fn gtk_widget_queue_draw(widget: Handle);
    pub fn gtk_widget_set_cursor_from_name(widget: Handle, name: *const c_char);
    pub fn gtk_widget_get_native(widget: Handle) -> Handle;
    pub fn gtk_native_get_surface(native: Handle) -> Handle;
    pub fn gtk_gesture_click_new() -> Handle;
    pub fn gtk_event_controller_motion_new() -> Handle;
    pub fn gtk_event_controller_key_new() -> Handle;
    pub fn gtk_widget_get_width(widget: Handle) -> c_int;
    pub fn gtk_widget_get_height(widget: Handle) -> c_int;
    pub fn gtk_event_controller_get_current_event(controller: Handle) -> Handle;
    pub fn gdk_event_get_device(event: Handle) -> Handle;
    pub fn gdk_event_get_time(event: Handle) -> c_uint;
    pub fn gdk_toplevel_begin_move(
        toplevel: Handle,
        device: Handle,
        button: c_int,
        x: c_double,
        y: c_double,
        timestamp: c_uint,
    );
    pub fn gdk_toplevel_begin_resize(
        toplevel: Handle,
        edge: c_int,
        device: Handle,
        button: c_int,
        x: c_double,
        y: c_double,
        timestamp: c_uint,
    );
    pub fn gdk_toplevel_get_state(toplevel: Handle) -> c_uint;
    pub fn gtk_file_chooser_native_new(
        title: *const c_char,
        parent: Handle,
        action: c_int,
        accept: *const c_char,
        cancel: *const c_char,
    ) -> Handle;
    pub fn gtk_native_dialog_show(dialog: Handle);
    pub fn gtk_native_dialog_destroy(dialog: Handle);
    pub fn gtk_file_chooser_get_file(chooser: Handle) -> Handle;
    pub fn gtk_file_chooser_add_filter(chooser: Handle, filter: Handle);
    pub fn gtk_file_filter_new() -> Handle;
    pub fn gtk_file_filter_set_name(filter: Handle, name: *const c_char);
    pub fn gtk_file_filter_add_suffix(filter: Handle, suffix: *const c_char);
}

#[cfg_attr(
    unix,
    link(name = "libgobject-2.0.so.0", kind = "dylib", modifiers = "+verbatim")
)]
#[cfg_attr(windows, link(name = "gobject-2.0"))]
unsafe extern "C" {
    pub fn g_signal_connect_data(
        instance: Handle,
        signal: *const c_char,
        callback: unsafe extern "C" fn(),
        data: Handle,
        destroy: Option<unsafe extern "C" fn()>,
        flags: c_uint,
    ) -> usize;
    pub fn g_object_ref(object: Handle) -> Handle;
    pub fn g_object_unref(object: Handle);
}

#[cfg_attr(
    unix,
    link(name = "libglib-2.0.so.0", kind = "dylib", modifiers = "+verbatim")
)]
#[cfg_attr(windows, link(name = "glib-2.0"))]
unsafe extern "C" {
    pub fn g_set_application_name(name: *const c_char);
    pub fn g_set_prgname(name: *const c_char);
    pub fn g_setenv(variable: *const c_char, value: *const c_char, overwrite: c_int) -> c_int;
    pub fn g_main_loop_new(context: Handle, is_running: c_int) -> Handle;
    pub fn g_main_loop_run(main_loop: Handle);
    pub fn g_main_loop_quit(main_loop: Handle);
    pub fn g_main_loop_unref(main_loop: Handle);
    pub fn g_timeout_add(interval: c_uint, callback: SourceFn, data: Handle) -> c_uint;
    pub fn g_idle_add(callback: SourceFn, data: Handle) -> c_uint;
    pub fn g_source_remove(tag: c_uint) -> c_int;
    pub fn g_free(ptr: Handle);
}

#[cfg_attr(
    unix,
    link(name = "libgio-2.0.so.0", kind = "dylib", modifiers = "+verbatim")
)]
#[cfg_attr(windows, link(name = "gio-2.0"))]
unsafe extern "C" {
    pub fn g_file_get_path(file: Handle) -> *mut c_char;
}

#[cfg_attr(
    unix,
    link(name = "libcairo.so.2", kind = "dylib", modifiers = "+verbatim")
)]
#[cfg_attr(windows, link(name = "cairo"))]
unsafe extern "C" {
    pub fn cairo_save(cr: Handle);
    pub fn cairo_identity_matrix(cr: Handle);
    pub fn cairo_new_path(cr: Handle);
    pub fn cairo_copy_path(cr: Handle) -> Handle;
    pub fn cairo_append_path(cr: Handle, path: Handle);
    pub fn cairo_path_destroy(path: Handle);
    pub fn cairo_restore(cr: Handle);
    pub fn cairo_set_source_rgba(cr: Handle, r: f64, g: f64, b: f64, a: f64);
    pub fn cairo_set_source_surface(cr: Handle, surface: Handle, x: f64, y: f64);
    pub fn cairo_mask(cr: Handle, pattern: Handle);
    pub fn cairo_mask_surface(cr: Handle, surface: Handle, x: f64, y: f64);
    pub fn cairo_set_source(cr: Handle, pattern: Handle);
    pub fn cairo_get_source(cr: Handle) -> Handle;
    pub fn cairo_pattern_set_filter(pattern: Handle, filter: c_int);
    pub fn cairo_pattern_set_extend(pattern: Handle, extend: c_int);
    pub fn cairo_set_line_width(cr: Handle, width: f64);
    pub fn cairo_set_line_cap(cr: Handle, cap: c_int);
    pub fn cairo_set_line_join(cr: Handle, join: c_int);
    pub fn cairo_rectangle(cr: Handle, x: f64, y: f64, w: f64, h: f64);
    pub fn cairo_arc(cr: Handle, x: f64, y: f64, radius: f64, angle1: f64, angle2: f64);
    pub fn cairo_curve_to(cr: Handle, x1: f64, y1: f64, x2: f64, y2: f64, x3: f64, y3: f64);
    pub fn cairo_move_to(cr: Handle, x: f64, y: f64);
    pub fn cairo_line_to(cr: Handle, x: f64, y: f64);
    pub fn cairo_close_path(cr: Handle);
    pub fn cairo_new_sub_path(cr: Handle);
    pub fn cairo_fill(cr: Handle);
    pub fn cairo_fill_preserve(cr: Handle);
    pub fn cairo_stroke(cr: Handle);
    pub fn cairo_clip(cr: Handle);
    pub fn cairo_set_operator(cr: Handle, operator: c_int);
    pub fn cairo_paint(cr: Handle);
    pub fn cairo_push_group(cr: Handle);
    pub fn cairo_pop_group_to_source(cr: Handle);
    pub fn cairo_paint_with_alpha(cr: Handle, alpha: f64);
    pub fn cairo_translate(cr: Handle, x: f64, y: f64);
    pub fn cairo_scale(cr: Handle, x: f64, y: f64);
    pub fn cairo_transform(cr: Handle, matrix: *const [f64; 6]);
    pub fn cairo_rotate(cr: Handle, radians: f64);
    pub fn cairo_pattern_create_radial(
        x0: f64,
        y0: f64,
        r0: f64,
        x1: f64,
        y1: f64,
        r1: f64,
    ) -> Handle;
    pub fn cairo_pattern_create_linear(x0: f64, y0: f64, x1: f64, y1: f64) -> Handle;
    pub fn cairo_pattern_add_color_stop_rgba(
        pattern: Handle,
        offset: f64,
        r: f64,
        g: f64,
        b: f64,
        a: f64,
    );
    pub fn cairo_pattern_destroy(pattern: Handle);
    pub fn cairo_image_surface_create(format: c_int, width: c_int, height: c_int) -> Handle;
    pub fn cairo_surface_write_to_png(surface: Handle, path: *const c_char) -> c_int;
    pub fn cairo_surface_flush(surface: Handle);
    pub fn cairo_surface_mark_dirty(surface: Handle);
    pub fn cairo_image_surface_get_data(surface: Handle) -> *mut u8;
    pub fn cairo_image_surface_get_stride(surface: Handle) -> c_int;
    pub fn cairo_surface_destroy(surface: Handle);
    pub fn cairo_create(surface: Handle) -> Handle;
    pub fn cairo_destroy(cr: Handle);
}

#[cfg_attr(
    unix,
    link(
        name = "libpangocairo-1.0.so.0",
        kind = "dylib",
        modifiers = "+verbatim"
    )
)]
#[cfg_attr(windows, link(name = "pangocairo-1.0"))]
unsafe extern "C" {
    pub fn pango_cairo_font_map_get_default() -> Handle;
    pub fn pango_cairo_layout_path(cr: Handle, layout: Handle);
    pub fn pango_cairo_show_layout(cr: Handle, layout: Handle);
}

#[cfg_attr(
    unix,
    link(name = "libpango-1.0.so.0", kind = "dylib", modifiers = "+verbatim")
)]
#[cfg_attr(windows, link(name = "pango-1.0"))]
unsafe extern "C" {
    pub fn pango_font_map_create_context(map: Handle) -> Handle;
    pub fn pango_font_description_from_string(text: *const c_char) -> Handle;
    pub fn pango_font_description_set_absolute_size(font: Handle, size: f64);
    pub fn pango_font_description_free(font: Handle);
    pub fn pango_layout_new(context: Handle) -> Handle;
    pub fn pango_layout_set_text(layout: Handle, text: *const c_char, length: c_int);
    pub fn pango_layout_set_font_description(layout: Handle, font: Handle);
    pub fn pango_layout_set_alignment(layout: Handle, alignment: c_int);
    pub fn pango_layout_set_attributes(layout: Handle, attrs: Handle);
    pub fn pango_attr_list_new() -> Handle;
    pub fn pango_attr_list_insert(attrs: Handle, attr: Handle);
    pub fn pango_attr_list_unref(attrs: Handle);
    pub fn pango_attr_letter_spacing_new(spacing: c_int) -> Handle;
    pub fn pango_layout_set_width(layout: Handle, width: c_int);
    pub fn pango_layout_set_height(layout: Handle, height: c_int);
    pub fn pango_layout_set_wrap(layout: Handle, wrap: c_int);
    pub fn pango_layout_set_ellipsize(layout: Handle, ellipsize: c_int);
    pub fn pango_layout_set_auto_dir(layout: Handle, auto_dir: c_int);
    pub fn pango_layout_index_to_pos(layout: Handle, index: c_int, pos: *mut [c_int; 4]);
    pub fn pango_layout_get_pixel_extents(
        layout: Handle,
        ink: *mut [i32; 4],
        logical: *mut [i32; 4],
    );
    pub fn pango_layout_get_pixel_size(layout: Handle, width: *mut c_int, height: *mut c_int);

}
