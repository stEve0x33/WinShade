#![allow(non_snake_case, non_camel_case_types)]

use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CString};
use std::fs;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use ksni::blocking::TrayMethods;

use crate::animator::SmoothMaskAnimator;
use crate::config::{EscHoldAction, HotkeyBinding, MaskMode, MonitorScope, TintPreset};
use crate::platform::{
    build_spotlight_lut, render_hud_pill_buffer, render_spotlight_buffer, BackendCommand,
    MonitorDesc, SharedEngineState,
};

#[repr(C)]
struct XVisualInfo {
    visual: *mut c_void,
    visualid: c_ulong,
    screen: c_int,
    depth: c_int,
    class: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    colormap_size: c_int,
    bits_per_rgb: c_int,
}

#[repr(C)]
struct XSetWindowAttributes {
    background_pixmap: c_ulong,
    background_pixel: c_ulong,
    border_pixmap: c_ulong,
    border_pixel: c_ulong,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: c_int,
    event_mask: c_long,
    do_not_propagate_mask: c_long,
    override_redirect: c_int,
    colormap: c_ulong,
    cursor: c_ulong,
}

#[repr(C)]
struct XColor {
    pixel: c_ulong,
    red: u16,
    green: u16,
    blue: u16,
    flags: c_char,
    pad: c_char,
}

#[repr(C)]
struct XRRMonitorInfo {
    name: c_ulong,
    primary: c_int,
    automatic: c_int,
    noutput: c_int,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    mwidth: c_int,
    mheight: c_int,
    outputs: *mut c_ulong,
}

#[repr(C)]
struct XScreenSaverInfo {
    window: c_ulong,
    state: c_int,
    kind: c_int,
    til_or_since: c_ulong,
    idle: c_ulong,
    event_mask: c_ulong,
}

#[repr(C)]
struct XImage {
    width: c_int,
    height: c_int,
    xoffset: c_int,
    format: c_int,
    data: *mut c_char,
    byte_order: c_int,
    bitmap_unit: c_int,
    bitmap_bit_order: c_int,
    bitmap_pad: c_int,
    depth: c_int,
    bytes_per_line: c_int,
    bits_per_pixel: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    obdata: *mut c_void,
}

struct LinuxMonitorWin {
    desc: MonitorDesc,
    win: c_ulong,
    gc: *mut c_void,
    mapped: bool,
    blocking_input: bool,
    pixel_buf: Vec<u32>,
}

struct X11DynamicEngine {
    dpy: *mut c_void,
    root: c_ulong,
    visual: *mut c_void,
    depth: c_int,
    has_argb32: bool,
    invisible_cursor: c_ulong,
    monitors: Vec<LinuxMonitorWin>,
    hud_win: c_ulong,
    hud_gc: *mut c_void,
    hud_mapped: bool,
    hud_buf: Vec<u32>,

    x_intern_atom: unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong,
    x_change_property: unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, c_ulong, c_int, c_int, *const u8, c_int) -> c_int,
    x_map_raised: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int,
    x_unmap_window: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int,
    x_set_win_bg: unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong) -> c_int,
    x_clear_win: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int,
    x_define_cursor: unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong) -> c_int,
    x_undefine_cursor: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int,
    x_flush: unsafe extern "C" fn(*mut c_void) -> c_int,
    x_keysym_to_keycode: unsafe extern "C" fn(*mut c_void, c_ulong) -> u8,
    x_query_keymap: unsafe extern "C" fn(*mut c_void, *mut u8) -> c_int,
    x_query_pointer: unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        *mut c_ulong,
        *mut c_ulong,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_uint,
    ) -> c_int,
    x_create_image: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        c_uint,
        c_int,
        c_int,
        *mut c_char,
        c_uint,
        c_uint,
        c_int,
        c_int,
    ) -> *mut XImage,
    x_put_image: unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_void, *mut XImage, c_int, c_int, c_int, c_int, c_uint, c_uint) -> c_int,

    xfixes_create_region: Option<unsafe extern "C" fn(*mut c_void, *const c_void, c_int) -> c_ulong>,
    xfixes_set_shape: Option<unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int, c_int, c_ulong)>,
    xfixes_destroy_region: Option<unsafe extern "C" fn(*mut c_void, c_ulong)>,

    xss_alloc_info: Option<unsafe extern "C" fn() -> *mut XScreenSaverInfo>,
    xss_query_info: Option<unsafe extern "C" fn(*mut c_void, c_ulong, *mut XScreenSaverInfo) -> c_int>,
    x_free: unsafe extern "C" fn(*mut c_void) -> c_int,
}

impl X11DynamicEngine {
    unsafe fn try_init() -> Option<Self> {
        let x11_name = CString::new("libX11.so.6").ok()?;
        let lib = libc::dlopen(x11_name.as_ptr(), libc::RTLD_LAZY);
        if lib.is_null() {
            return None;
        }
        macro_rules! sym {
            ($h:expr, $n:expr, $t:ty) => {{
                let cn = CString::new($n).ok()?;
                let p = libc::dlsym($h, cn.as_ptr());
                if p.is_null() {
                    return None;
                }
                std::mem::transmute::<*mut c_void, $t>(p)
            }};
        }

        let x_open_display = sym!(lib, "XOpenDisplay", unsafe extern "C" fn(*const c_char) -> *mut c_void);
        let dpy = x_open_display(null());
        if dpy.is_null() {
            return None;
        }

        let x_default_screen = sym!(lib, "XDefaultScreen", unsafe extern "C" fn(*mut c_void) -> c_int);
        let x_root_window = sym!(lib, "XRootWindow", unsafe extern "C" fn(*mut c_void, c_int) -> c_ulong);
        let x_display_width = sym!(lib, "XDisplayWidth", unsafe extern "C" fn(*mut c_void, c_int) -> c_int);
        let x_display_height = sym!(lib, "XDisplayHeight", unsafe extern "C" fn(*mut c_void, c_int) -> c_int);
        let x_default_visual = sym!(lib, "XDefaultVisual", unsafe extern "C" fn(*mut c_void, c_int) -> *mut c_void);
        let x_default_depth = sym!(lib, "XDefaultDepth", unsafe extern "C" fn(*mut c_void, c_int) -> c_int);
        let x_match_visual = sym!(lib, "XMatchVisualInfo", unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, *mut XVisualInfo) -> c_int);
        let x_create_colormap = sym!(lib, "XCreateColormap", unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_void, c_int) -> c_ulong);
        let x_create_window = sym!(
            lib,
            "XCreateWindow",
            unsafe extern "C" fn(
                *mut c_void,
                c_ulong,
                c_int,
                c_int,
                c_uint,
                c_uint,
                c_uint,
                c_int,
                c_uint,
                *mut c_void,
                c_ulong,
                *mut XSetWindowAttributes,
            ) -> c_ulong
        );
        let x_create_gc = sym!(lib, "XCreateGC", unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, *const c_void) -> *mut c_void);
        let x_create_bitmap = sym!(lib, "XCreateBitmapFromData", unsafe extern "C" fn(*mut c_void, c_ulong, *const c_char, c_uint, c_uint) -> c_ulong);
        let x_create_pixmap_cursor = sym!(lib, "XCreatePixmapCursor", unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, *mut XColor, *mut XColor, c_uint, c_uint) -> c_ulong);
        let x_free_pixmap = sym!(lib, "XFreePixmap", unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int);

        let scr = x_default_screen(dpy);
        let root = x_root_window(dpy, scr);

        // Prefer 32-bit TrueColor ARGB visual for per-pixel feathered Spotlight & antialiased SDF HUD!
        let mut vinfo: XVisualInfo = std::mem::zeroed();
        let (visual, depth, colormap, has_argb32) = if x_match_visual(dpy, scr, 32, 4 /* TrueColor */, &mut vinfo) != 0 {
            let cmap = x_create_colormap(dpy, root, vinfo.visual, 0);
            (vinfo.visual, 32, cmap, true)
        } else {
            (x_default_visual(dpy, scr), x_default_depth(dpy, scr), 0, false)
        };

        // Invisible 1x1 cursor for PrivacyLock mode
        let zero_bits: [c_char; 1] = [0];
        let blank_pm = x_create_bitmap(dpy, root, zero_bits.as_ptr(), 1, 1);
        let mut black_col: XColor = std::mem::zeroed();
        let invisible_cursor = x_create_pixmap_cursor(dpy, blank_pm, blank_pm, &mut black_col, &mut black_col, 0, 0);
        x_free_pixmap(dpy, blank_pm);

        // Enumerate monitors via libXrandr.so.2 if available, otherwise fallback to full root display
        let mut mon_descs = Vec::new();
        let rr_name = CString::new("libXrandr.so.2").unwrap();
        let rr_lib = libc::dlopen(rr_name.as_ptr(), libc::RTLD_LAZY);
        if !rr_lib.is_null() {
            let fn_get = libc::dlsym(rr_lib, CString::new("XRRGetMonitors").unwrap().as_ptr());
            let fn_free = libc::dlsym(rr_lib, CString::new("XRRFreeMonitors").unwrap().as_ptr());
            if !fn_get.is_null() && !fn_free.is_null() {
                let xrr_get: unsafe extern "C" fn(*mut c_void, c_ulong, c_int, *mut c_int) -> *mut XRRMonitorInfo =
                    std::mem::transmute(fn_get);
                let xrr_free: unsafe extern "C" fn(*mut XRRMonitorInfo) = std::mem::transmute(fn_free);
                let mut nmon: c_int = 0;
                let ptr = xrr_get(dpy, root, 1, &mut nmon);
                if !ptr.is_null() && nmon > 0 {
                    let slice = std::slice::from_raw_parts(ptr, nmon as usize);
                    for (idx, m) in slice.iter().enumerate() {
                        mon_descs.push(MonitorDesc {
                            index: idx + 1,
                            is_primary: m.primary != 0 || idx == 0,
                            x: m.x,
                            y: m.y,
                            width: m.width.max(1),
                            height: m.height.max(1),
                            scale_percent: 100,
                        });
                    }
                    xrr_free(ptr);
                }
            }
        }
        if mon_descs.is_empty() {
            mon_descs.push(MonitorDesc {
                index: 1,
                is_primary: true,
                x: 0,
                y: 0,
                width: x_display_width(dpy, scr).max(640),
                height: x_display_height(dpy, scr).max(480),
                scale_percent: 100,
            });
        }

        let make_overlay = |x: i32, y: i32, w: i32, h: i32| -> (c_ulong, *mut c_void) {
            let mut attrs: XSetWindowAttributes = std::mem::zeroed();
            attrs.override_redirect = 1;
            attrs.background_pixel = 0;
            attrs.border_pixel = 0;
            attrs.colormap = colormap;
            let mut mask: c_ulong = (1 << 1) | (1 << 3) | (1 << 9); // BackPixel | BorderPixel | OverrideRedirect
            if has_argb32 {
                mask |= 1 << 13; // CWColormap
            }
            let win = x_create_window(
                dpy,
                root,
                x,
                y,
                w as c_uint,
                h as c_uint,
                0,
                depth,
                1, // InputOutput
                visual,
                mask,
                &mut attrs,
            );
            let gc = x_create_gc(dpy, win, 0, null());
            (win, gc)
        };

        let mut monitors = Vec::with_capacity(mon_descs.len());
        let mut hud_x = 400;
        let mut hud_y = 600;
        for desc in mon_descs {
            if desc.is_primary {
                hud_x = desc.x + (desc.width - 260) / 2;
                hud_y = desc.y + desc.height - 130;
            }
            let (win, gc) = make_overlay(desc.x, desc.y, desc.width, desc.height);
            monitors.push(LinuxMonitorWin {
                desc,
                win,
                gc,
                mapped: false,
                blocking_input: false,
                pixel_buf: Vec::new(),
            });
        }

        let (hud_win, hud_gc) = make_overlay(hud_x, hud_y, 260, 52);

        // Optional libXfixes for hardware click-through
        let xf_lib = libc::dlopen(CString::new("libXfixes.so.3").unwrap().as_ptr(), libc::RTLD_LAZY);
        let (xfixes_create_region, xfixes_set_shape, xfixes_destroy_region) = if !xf_lib.is_null() {
            let p1 = libc::dlsym(xf_lib, CString::new("XFixesCreateRegion").unwrap().as_ptr());
            let p2 = libc::dlsym(xf_lib, CString::new("XFixesSetWindowShapeRegion").unwrap().as_ptr());
            let p3 = libc::dlsym(xf_lib, CString::new("XFixesDestroyRegion").unwrap().as_ptr());
            if !p1.is_null() && !p2.is_null() && !p3.is_null() {
                (
                    Some(std::mem::transmute(p1)),
                    Some(std::mem::transmute(p2)),
                    Some(std::mem::transmute(p3)),
                )
            } else {
                (None, None, None)
            }
        } else {
            (None, None, None)
        };

        // Optional libXss for idle time detection
        let xss_lib = libc::dlopen(CString::new("libXss.so.1").unwrap().as_ptr(), libc::RTLD_LAZY);
        let (xss_alloc_info, xss_query_info) = if !xss_lib.is_null() {
            let p1 = libc::dlsym(xss_lib, CString::new("XScreenSaverAllocInfo").unwrap().as_ptr());
            let p2 = libc::dlsym(xss_lib, CString::new("XScreenSaverQueryInfo").unwrap().as_ptr());
            if !p1.is_null() && !p2.is_null() {
                (Some(std::mem::transmute(p1)), Some(std::mem::transmute(p2)))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        let engine = Self {
            dpy,
            root,
            visual,
            depth,
            has_argb32,
            invisible_cursor,
            monitors,
            hud_win,
            hud_gc,
            hud_mapped: false,
            hud_buf: vec![0u32; 260 * 52],
            x_intern_atom: sym!(lib, "XInternAtom", _),
            x_change_property: sym!(lib, "XChangeProperty", _),
            x_map_raised: sym!(lib, "XMapRaised", _),
            x_unmap_window: sym!(lib, "XUnmapWindow", _),
            x_set_win_bg: sym!(lib, "XSetWindowBackground", _),
            x_clear_win: sym!(lib, "XClearWindow", _),
            x_define_cursor: sym!(lib, "XDefineCursor", _),
            x_undefine_cursor: sym!(lib, "XUndefineCursor", _),
            x_flush: sym!(lib, "XFlush", _),
            x_keysym_to_keycode: sym!(lib, "XKeysymToKeycode", _),
            x_query_keymap: sym!(lib, "XQueryKeymap", _),
            x_query_pointer: sym!(lib, "XQueryPointer", _),
            x_create_image: sym!(lib, "XCreateImage", _),
            x_put_image: sym!(lib, "XPutImage", _),
            xfixes_create_region,
            xfixes_set_shape,
            xfixes_destroy_region,
            xss_alloc_info,
            xss_query_info,
            x_free: sym!(lib, "XFree", _),
        };

        // Ensure HUD window is always click-through
        engine.set_click_through(engine.hud_win, true);
        Some(engine)
    }

    unsafe fn set_click_through(&self, win: c_ulong, click_through: bool) {
        if let (Some(create_reg), Some(set_shape), Some(destroy_reg)) = (
            self.xfixes_create_region,
            self.xfixes_set_shape,
            self.xfixes_destroy_region,
        ) {
            if click_through {
                let empty = create_reg(self.dpy, null(), 0);
                set_shape(self.dpy, win, 2 /* ShapeInput */, 0, 0, empty);
                destroy_reg(self.dpy, empty);
            } else {
                set_shape(self.dpy, win, 2, 0, 0, 0);
            }
        }
    }

    unsafe fn set_wm_opacity(&self, win: c_ulong, opacity: f32) {
        let atom_name = CString::new("_NET_WM_WINDOW_OPACITY").unwrap();
        let opacity_atom = (self.x_intern_atom)(self.dpy, atom_name.as_ptr(), 0);
        let op_u32 = (opacity.clamp(0.0, 1.0) as f64 * (u32::MAX as f64)) as c_ulong;
        (self.x_change_property)(
            self.dpy,
            win,
            opacity_atom,
            6, // XA_CARDINAL
            32,
            0,
            &op_u32 as *const _ as *const u8,
            1,
        );
    }

    unsafe fn blit_argb_buffer(&self, win: c_ulong, gc: *mut c_void, buf: &mut [u32], w: i32, h: i32) {
        let img = (self.x_create_image)(
            self.dpy,
            self.visual,
            self.depth as c_uint,
            2, // ZPixmap
            0,
            buf.as_mut_ptr() as *mut c_char,
            w as c_uint,
            h as c_uint,
            32,
            w * 4,
        );
        if !img.is_null() {
            (self.x_put_image)(self.dpy, win, gc, img, 0, 0, 0, 0, w as c_uint, h as c_uint);
            // Detach our Vec pointer before XFree so X11 does not free Rust's Vec!
            (*img).data = null_mut();
            (self.x_free)(img as *mut c_void);
        }
    }

    unsafe fn show_hud(&mut self, progress_arc: Option<f32>, bar_pct: Option<f32>) {
        if !self.has_argb32 {
            return;
        }
        render_hud_pill_buffer(&mut self.hud_buf, 260, 52, progress_arc, bar_pct);
        self.set_wm_opacity(self.hud_win, 1.0);
        if !self.hud_mapped {
            (self.x_map_raised)(self.dpy, self.hud_win);
            self.hud_mapped = true;
        }
        let mut tmp_buf = std::mem::take(&mut self.hud_buf);
        self.blit_argb_buffer(self.hud_win, self.hud_gc, &mut tmp_buf, 260, 52);
        self.hud_buf = tmp_buf;
        (self.x_flush)(self.dpy);
    }

    unsafe fn hide_hud(&mut self) {
        if self.hud_mapped {
            (self.x_unmap_window)(self.dpy, self.hud_win);
            (self.x_flush)(self.dpy);
            self.hud_mapped = false;
        }
    }

    unsafe fn query_cursor(&self) -> (i32, i32) {
        let mut r_ret = 0;
        let mut c_ret = 0;
        let mut rx = 0;
        let mut ry = 0;
        let mut wx = 0;
        let mut wy = 0;
        let mut mask = 0;
        (self.x_query_pointer)(self.dpy, self.root, &mut r_ret, &mut c_ret, &mut rx, &mut ry, &mut wx, &mut wy, &mut mask);
        (rx, ry)
    }

    unsafe fn apply_frame(
        &mut self,
        opacity: f32,
        rgb: [f32; 3],
        radius: f32,
        is_spotlight: bool,
        block_input: bool,
        scope: MonitorScope,
        lut: &mut [u32; 1024],
    ) {
        let total = self.monitors.len();
        let (cx, cy) = if is_spotlight { self.query_cursor() } else { (0, 0) };
        let outer_px = if is_spotlight && opacity > 0.002 {
            build_spotlight_lut(opacity, rgb, lut)
        } else {
            0
        };

        let solid_pixel = if self.has_argb32 {
            let a = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
            let pr = ((rgb[0] * opacity).round() as u32).min(255);
            let pg = ((rgb[1] * opacity).round() as u32).min(255);
            let pb = ((rgb[2] * opacity).round() as u32).min(255);
            ((a << 24) | (pr << 16) | (pg << 8) | pb) as c_ulong
        } else {
            ((rgb[0] as c_ulong) << 16) | ((rgb[1] as c_ulong) << 8) | (rgb[2] as c_ulong)
        };

        for idx in 0..total {
            let (desc, win, gc, mapped, blocking) = {
                let m = &self.monitors[idx];
                (m.desc.clone(), m.win, m.gc, m.mapped, m.blocking_input)
            };

            let cover = if total <= 1 {
                true
            } else {
                match scope {
                    MonitorScope::AllMonitors => true,
                    MonitorScope::PrimaryOnly => desc.is_primary,
                    MonitorScope::SecondaryOnly => !desc.is_primary,
                }
            };

            if !cover || opacity <= 0.002 {
                if mapped {
                    (self.x_unmap_window)(self.dpy, win);
                    self.set_click_through(win, true);
                    (self.x_undefine_cursor)(self.dpy, win);
                    self.monitors[idx].mapped = false;
                    self.monitors[idx].blocking_input = false;
                }
                continue;
            }

            if blocking != block_input || !mapped {
                self.set_click_through(win, !block_input);
                if block_input {
                    (self.x_define_cursor)(self.dpy, win, self.invisible_cursor);
                } else {
                    (self.x_undefine_cursor)(self.dpy, win);
                }
                self.monitors[idx].blocking_input = block_input;
            }

            if is_spotlight && self.has_argb32 {
                self.set_wm_opacity(win, 1.0);
                if !mapped {
                    (self.x_map_raised)(self.dpy, win);
                    self.monitors[idx].mapped = true;
                }
                let needed = (desc.width as usize) * (desc.height as usize);
                if self.monitors[idx].pixel_buf.len() != needed {
                    self.monitors[idx].pixel_buf.resize(needed, 0);
                }
                render_spotlight_buffer(
                    &mut self.monitors[idx].pixel_buf,
                    desc.width,
                    desc.height,
                    cx - desc.x,
                    cy - desc.y,
                    radius.round() as i32,
                    lut,
                    outer_px,
                );
                let mut temp_buf = std::mem::take(&mut self.monitors[idx].pixel_buf);
                self.blit_argb_buffer(win, gc, &mut temp_buf, desc.width, desc.height);
                self.monitors[idx].pixel_buf = temp_buf;
            } else {
                (self.x_set_win_bg)(self.dpy, win, solid_pixel);
                self.set_wm_opacity(win, if self.has_argb32 { 1.0 } else { opacity });
                if !mapped {
                    (self.x_map_raised)(self.dpy, win);
                    self.monitors[idx].mapped = true;
                }
                (self.x_clear_win)(self.dpy, win);
            }
        }
        (self.x_flush)(self.dpy);
    }

    unsafe fn key_down_in_keymap(&self, keymap: &[u8; 32], keysym: c_ulong) -> bool {
        let kc = (self.x_keysym_to_keycode)(self.dpy, keysym);
        kc != 0 && (keymap[(kc / 8) as usize] & (1 << (kc % 8))) != 0
    }

    unsafe fn query_keymap(&self) -> [u8; 32] {
        let mut keymap = [0u8; 32];
        (self.x_query_keymap)(self.dpy, keymap.as_mut_ptr());
        keymap
    }

    unsafe fn is_binding_pressed(&self, keymap: &[u8; 32], b: &HotkeyBinding) -> bool {
        if !b.is_configured() {
            return false;
        }
        let Some(ks) = b.to_x11_keysym() else {
            return false;
        };
        if !self.key_down_in_keymap(keymap, ks as c_ulong) {
            return false;
        }
        let ctrl = self.key_down_in_keymap(keymap, 0xFFE3) || self.key_down_in_keymap(keymap, 0xFFE4);
        let alt = self.key_down_in_keymap(keymap, 0xFFE9) || self.key_down_in_keymap(keymap, 0xFFEA);
        let shift = self.key_down_in_keymap(keymap, 0xFFE1) || self.key_down_in_keymap(keymap, 0xFFE2);
        let meta = self.key_down_in_keymap(keymap, 0xFFEB) || self.key_down_in_keymap(keymap, 0xFFEC);
        ctrl == b.ctrl && alt == b.alt && shift == b.shift && meta == b.meta
    }

    unsafe fn idle_seconds(&self) -> Option<u32> {
        let (alloc_fn, query_fn) = (self.xss_alloc_info?, self.xss_query_info?);
        let info = alloc_fn();
        if info.is_null() {
            return None;
        }
        let ok = query_fn(self.dpy, self.root, info);
        let idle_ms = (*info).idle;
        (self.x_free)(info as *mut c_void);
        if ok != 0 {
            Some((idle_ms / 1000) as u32)
        } else {
            None
        }
    }
}

// =========================================================================
// PURE-RUST LINUX D-BUS STATUS NOTIFIER TRAY (GNOME / KDE / Waybar / XFCE)
// =========================================================================
struct LinuxSniTray {
    state: Arc<SharedEngineState>,
    tx: mpsc::Sender<BackendCommand>,
}

impl ksni::Tray for LinuxSniTray {
    fn id(&self) -> String {
        "com.winshade.rust".into()
    }

    fn title(&self) -> String {
        "WinShade 幕隐".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let raw = include_bytes!("../../assets/icon_32_rgba.bin");
        // SNI spec requires Big-Endian ARGB32 byte order
        let mut argb_be = Vec::with_capacity(raw.len());
        for px in raw.chunks_exact(4) {
            argb_be.push(px[3]); // A
            argb_be.push(px[0]); // R
            argb_be.push(px[1]); // G
            argb_be.push(px[2]); // B
        }
        vec![ksni::Icon {
            width: 32,
            height: 32,
            data: argb_be,
        }]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.state.main_window_visible.store(true, Ordering::Relaxed);
        self.state.show_main_requested.store(true, Ordering::Relaxed);
        self.state.request_ui_repaint();
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        let enabled = self.state.is_enabled.load(Ordering::Relaxed);
        let pct = (self.state.settings.lock().unwrap().effective_target_opacity() * 100.0).round() as u32;
        let toggle_lbl = if enabled {
            format!("渐变关闭全局遮罩 ({}%)", pct)
        } else {
            format!("渐变启用全局遮罩 ({}%)", pct)
        };

        vec![
            StandardItem {
                label: toggle_lbl,
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(BackendCommand::ToggleFade);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "预设：夜间暖调护眼 (40%)".into(),
                activate: Box::new(|this: &mut Self| apply_linux_preset(this, MaskMode::Uniform, TintPreset::WarmAmber, 0.40)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "预设：OLED 纯黑省电 (72%)".into(),
                activate: Box::new(|this: &mut Self| apply_linux_preset(this, MaskMode::Uniform, TintPreset::PureBlack, 0.72)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "预设：防窥聚光灯视窗 (88%)".into(),
                activate: Box::new(|this: &mut Self| apply_linux_preset(this, MaskMode::Spotlight, TintPreset::PureBlack, 0.88)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "立即 100% 极暗隐私息屏锁".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(BackendCommand::ActivatePrivacyBlackout);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "打开 WinShade 控制面板".into(),
                activate: Box::new(|this: &mut Self| {
                    this.state.main_window_visible.store(true, Ordering::Relaxed);
                    this.state.show_main_requested.store(true, Ordering::Relaxed);
                    this.state.request_ui_repaint();
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "安全清除遮罩并退出".into(),
                activate: Box::new(|this: &mut Self| {
                    this.state.exit_requested.store(true, Ordering::Relaxed);
                    let _ = this.tx.send(BackendCommand::Shutdown);
                    this.state.request_ui_repaint();
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

fn apply_linux_preset(tray: &mut LinuxSniTray, mode: MaskMode, tint: TintPreset, op: f32) {
    {
        let mut g = tray.state.settings.lock().unwrap();
        g.mode = mode;
        g.tint = tint;
        g.target_opacity = op;
        g.save();
    }
    if !tray.state.is_enabled.load(Ordering::Relaxed) {
        let _ = tray.tx.send(BackendCommand::EnableFade);
    } else {
        let _ = tray.tx.send(BackendCommand::SyncSettings { rebind_hotkeys: false });
    }
}

pub fn spawn(state: Arc<SharedEngineState>, tx: mpsc::Sender<BackendCommand>, rx: mpsc::Receiver<BackendCommand>) {
    // Spawn pure-Rust D-Bus StatusNotifierItem tray (silently tolerated if no session D-Bus is present)
    let tray_state = state.clone();
    let tray_tx = tx.clone();
    let _ = std::thread::Builder::new()
        .name("winshade-linux-sni-tray".into())
        .spawn(move || {
            let tray = LinuxSniTray {
                state: tray_state,
                tx: tray_tx,
            };
            let _handle = tray.spawn();
            // Keep thread alive while app runs
            std::thread::park();
        });

    std::thread::Builder::new()
        .name("winshade-linux-compositor".into())
        .spawn(move || unsafe {
            let mut x11 = X11DynamicEngine::try_init();
            let pure_wayland = x11.is_none();
            state.uses_viewport_overlay_fallback.store(pure_wayland, Ordering::Relaxed);
            state.esc_hook_ready.store(x11.is_some(), Ordering::Relaxed);
            if let Ok(mut hk) = state.hotkey_status.lock() {
                *hk = [x11.is_some(); 4];
            }

            if let Some(api) = &x11 {
                if let Ok(mut m) = state.monitors.lock() {
                    *m = api.monitors.iter().map(|slot| slot.desc.clone()).collect();
                }
            }

            let init_cfg = state.settings.lock().unwrap().clone();
            let mut animator = SmoothMaskAnimator::new(init_cfg.tint.rgb_f32(), init_cfg.spotlight_radius as f32);
            let mut lut = [0u32; 1024];

            let mut esc_since: Option<Instant> = None;
            let mut esc_fired = false;
            let mut esc_hud_shown = false;
            let mut brief_hud_until: Option<Instant> = None;
            let mut enabled_by_idle = false;
            let mut prev_hk = [false; 4];
            let mut last_hk_fire = Instant::now() - Duration::from_secs(1);

            loop {
                let active_spotlight = x11.is_some()
                    && state.is_enabled.load(Ordering::Relaxed)
                    && state.settings.lock().unwrap().mode == MaskMode::Spotlight
                    && animator.current_opacity > 0.002;
                let wait = if animator.is_animating() || active_spotlight {
                    Duration::from_millis(12)
                } else {
                    Duration::from_millis(40)
                };

                if let Ok(cmd) = rx.recv_timeout(wait) {
                    match cmd {
                        BackendCommand::ToggleFade => {
                            let next = !state.is_enabled.load(Ordering::Relaxed);
                            state.is_enabled.store(next, Ordering::Relaxed);
                            enabled_by_idle = false;
                            let cfg = state.settings.lock().unwrap().clone();
                            animator.begin_toggle_fade(
                                if next { cfg.effective_target_opacity() } else { 0.0 },
                                cfg.tint.rgb_f32(),
                                cfg.spotlight_radius as f32,
                                cfg.fade_duration_ms,
                            );
                        }
                        BackendCommand::EnableFade => {
                            state.is_enabled.store(true, Ordering::Relaxed);
                            let cfg = state.settings.lock().unwrap().clone();
                            animator.begin_toggle_fade(
                                cfg.effective_target_opacity(),
                                cfg.tint.rgb_f32(),
                                cfg.spotlight_radius as f32,
                                cfg.fade_duration_ms,
                            );
                        }
                        BackendCommand::DisableFade => {
                            state.is_enabled.store(false, Ordering::Relaxed);
                            enabled_by_idle = false;
                            let cfg = state.settings.lock().unwrap().clone();
                            animator.begin_toggle_fade(0.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms);
                        }
                        BackendCommand::ActivatePrivacyBlackout => {
                            let mut g = state.settings.lock().unwrap();
                            g.mode = MaskMode::PrivacyLock;
                            let cfg = g.clone();
                            drop(g);
                            state.is_enabled.store(true, Ordering::Relaxed);
                            animator.begin_toggle_fade(1.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms.min(300));
                        }
                        BackendCommand::SyncSettings { .. } => {
                            if state.is_enabled.load(Ordering::Relaxed) {
                                let cfg = state.settings.lock().unwrap().clone();
                                animator.set_concentration_target(
                                    cfg.effective_target_opacity(),
                                    cfg.tint.rgb_f32(),
                                    cfg.spotlight_radius as f32,
                                    cfg.concentration_fade_ms,
                                );
                            }
                        }
                        BackendCommand::Shutdown => break,
                    }
                }

                // X11 Global Hotkeys & 5-Second ESC Hold via XQueryKeymap
                if let Some(api) = x11.as_mut() {
                    let keymap = api.query_keymap();
                    let recording = state.is_recording_shortcut.load(Ordering::Relaxed);

                    if !recording {
                        let mut cfg = state.settings.lock().unwrap().clone();
                        let cur = [
                            api.is_binding_pressed(&keymap, &cfg.toggle_hotkey),
                            api.is_binding_pressed(&keymap, &cfg.increase_opacity_hotkey),
                            api.is_binding_pressed(&keymap, &cfg.decrease_opacity_hotkey),
                            api.is_binding_pressed(&keymap, &cfg.privacy_blackout_hotkey),
                        ];
                        if last_hk_fire.elapsed() > Duration::from_millis(200) {
                            if cur[0] && !prev_hk[0] {
                                last_hk_fire = Instant::now();
                                let next = !state.is_enabled.load(Ordering::Relaxed);
                                state.is_enabled.store(next, Ordering::Relaxed);
                                animator.begin_toggle_fade(
                                    if next { cfg.effective_target_opacity() } else { 0.0 },
                                    cfg.tint.rgb_f32(),
                                    cfg.spotlight_radius as f32,
                                    cfg.fade_duration_ms,
                                );
                                if cfg.show_shortcut_osd {
                                    api.show_hud(None, Some(if next { cfg.effective_target_opacity() * 100.0 } else { 0.0 }));
                                    brief_hud_until = Some(Instant::now() + Duration::from_millis(950));
                                }
                            } else if cur[1] && !prev_hk[1] {
                                last_hk_fire = Instant::now();
                                cfg.target_opacity = (cfg.target_opacity + 0.10).clamp(0.05, 1.0);
                                *state.settings.lock().unwrap() = cfg.clone();
                                cfg.save();
                                state.is_enabled.store(true, Ordering::Relaxed);
                                animator.set_concentration_target(
                                    cfg.effective_target_opacity(),
                                    cfg.tint.rgb_f32(),
                                    cfg.spotlight_radius as f32,
                                    cfg.concentration_fade_ms.max(160),
                                );
                                if cfg.show_shortcut_osd {
                                    api.show_hud(None, Some(cfg.effective_target_opacity() * 100.0));
                                    brief_hud_until = Some(Instant::now() + Duration::from_millis(850));
                                }
                            } else if cur[2] && !prev_hk[2] {
                                last_hk_fire = Instant::now();
                                if cfg.mode == MaskMode::PrivacyLock {
                                    cfg.mode = MaskMode::Uniform;
                                    cfg.target_opacity = 0.90;
                                } else {
                                    cfg.target_opacity = (cfg.target_opacity - 0.10).clamp(0.05, 1.0);
                                }
                                *state.settings.lock().unwrap() = cfg.clone();
                                cfg.save();
                                if state.is_enabled.load(Ordering::Relaxed) {
                                    animator.set_concentration_target(
                                        cfg.effective_target_opacity(),
                                        cfg.tint.rgb_f32(),
                                        cfg.spotlight_radius as f32,
                                        cfg.concentration_fade_ms.max(160),
                                    );
                                }
                                if cfg.show_shortcut_osd {
                                    api.show_hud(None, Some(cfg.effective_target_opacity() * 100.0));
                                    brief_hud_until = Some(Instant::now() + Duration::from_millis(850));
                                }
                            } else if cur[3] && !prev_hk[3] {
                                last_hk_fire = Instant::now();
                                let locked = state.is_enabled.load(Ordering::Relaxed) && cfg.mode == MaskMode::PrivacyLock;
                                if locked {
                                    state.is_enabled.store(false, Ordering::Relaxed);
                                    animator.begin_toggle_fade(0.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms);
                                } else {
                                    cfg.mode = MaskMode::PrivacyLock;
                                    *state.settings.lock().unwrap() = cfg.clone();
                                    state.is_enabled.store(true, Ordering::Relaxed);
                                    animator.begin_toggle_fade(1.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms.min(300));
                                }
                            }
                        }
                        prev_hk = cur;
                    }

                    let esc_down = !recording && api.key_down_in_keymap(&keymap, 0xFF1B);
                    if esc_down {
                        let st = *esc_since.get_or_insert_with(Instant::now);
                        if !esc_fired {
                            let el = st.elapsed().as_secs_f32();
                            let prog = (el / 5.0).clamp(0.0, 1.0);
                            state.set_esc_hold_progress(prog);
                            if el >= 0.55 && state.settings.lock().unwrap().show_esc_countdown_hud {
                                esc_hud_shown = true;
                                api.show_hud(Some(prog), None);
                            }
                            if el >= 5.0 {
                                esc_fired = true;
                                esc_hud_shown = false;
                                api.hide_hud();
                                state.set_esc_hold_progress(0.0);
                                let act = state.settings.lock().unwrap().esc_action;
                                if act == EscHoldAction::DisableOverlayOnly {
                                    state.is_enabled.store(false, Ordering::Relaxed);
                                    let cfg = state.settings.lock().unwrap().clone();
                                    animator.begin_toggle_fade(0.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, 200);
                                } else {
                                    api.apply_frame(0.0, [0.0; 3], 260.0, false, false, MonitorScope::AllMonitors, &mut lut);
                                    state.exit_requested.store(true, Ordering::Relaxed);
                                    state.request_ui_repaint();
                                    break;
                                }
                            }
                        }
                    } else if esc_since.is_some() {
                        esc_since = None;
                        esc_fired = false;
                        state.set_esc_hold_progress(0.0);
                        if esc_hud_shown {
                            esc_hud_shown = false;
                            api.hide_hud();
                        }
                    }

                    if let Some(until) = brief_hud_until {
                        if Instant::now() >= until && !esc_hud_shown {
                            brief_hud_until = None;
                            api.hide_hud();
                        }
                    }

                    // Linux XScreenSaver Idle Auto-Dim
                    let (idle_mins, wake_on_in) = {
                        let g = state.settings.lock().unwrap();
                        (g.idle_auto_enable_minutes, g.wake_from_idle_on_input)
                    };
                    if idle_mins > 0 {
                        if let Some(idle_sec) = api.idle_seconds() {
                            let enabled = state.is_enabled.load(Ordering::Relaxed);
                            if !enabled && idle_sec >= idle_mins * 60 {
                                enabled_by_idle = true;
                                state.is_enabled.store(true, Ordering::Relaxed);
                                let cfg = state.settings.lock().unwrap().clone();
                                animator.begin_toggle_fade(cfg.effective_target_opacity(), cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, 850);
                            } else if enabled && enabled_by_idle && wake_on_in && idle_sec < 1 {
                                enabled_by_idle = false;
                                state.is_enabled.store(false, Ordering::Relaxed);
                                let cfg = state.settings.lock().unwrap().clone();
                                animator.begin_toggle_fade(0.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, 280);
                            }
                        }
                    }
                }

                // Advance smooth animator (serves both X11 hardware engine & Pure Wayland viewport fallback!)
                if animator.is_animating() || active_spotlight {
                    animator.step();
                    let op = animator.current_opacity;
                    let rgb = animator.current_rgb;
                    let rad = animator.current_radius;
                    state.set_live_opacity(op);
                    state.set_live_rgb(rgb);

                    if let Some(api) = x11.as_mut() {
                        let cfg = state.settings.lock().unwrap().clone();
                        let dragging = state.is_dragging_slider.load(Ordering::Relaxed);
                        let block = state.is_enabled.load(Ordering::Relaxed)
                            && cfg.mode == MaskMode::PrivacyLock
                            && cfg.block_input_in_privacy_lock
                            && !dragging;
                        api.apply_frame(
                            op,
                            rgb,
                            rad,
                            cfg.mode == MaskMode::Spotlight,
                            block,
                            cfg.monitor_target,
                            &mut lut,
                        );
                    }
                    state.request_ui_repaint();
                }
            }

            if let Some(api) = x11.as_mut() {
                api.hide_hud();
                api.apply_frame(0.0, [0.0; 3], 260.0, false, false, MonitorScope::AllMonitors, &mut lut);
            }
        })
        .expect("Failed to spawn Linux compositor");
}

fn autostart_path() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        PathBuf::from(xdg).join("autostart").join("winshade-rust.desktop")
    } else {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        home.join(".config").join("autostart").join("winshade-rust.desktop")
    }
}

pub fn is_linux_dark_mode() -> bool {
    if let Ok(out) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).to_lowercase();
            if s.contains("prefer-dark") {
                return true;
            }
            if s.contains("prefer-light") || s.contains("default") {
                return false;
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let kde = PathBuf::from(home).join(".config").join("kdeglobals");
        if let Ok(txt) = fs::read_to_string(kde) {
            let low = txt.to_lowercase();
            if low.contains("breezedark") || low.contains("dark") {
                return true;
            }
        }
    }
    true
}

pub fn is_autostart_enabled() -> bool {
    autostart_path().exists()
}

pub fn set_autostart_enabled(enable: bool) -> bool {
    let path = autostart_path();
    if enable {
        if let Ok(exe) = std::env::current_exe() {
            let _ = fs::create_dir_all(path.parent().unwrap());
            let entry = format!(
                "[Desktop Entry]\nType=Application\nName=WinShade Rust\nExec=\"{}\" --minimized\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
                exe.display()
            );
            return fs::write(path, entry).is_ok();
        }
        false
    } else {
        let _ = fs::remove_file(path);
        true
    }
}

pub fn environment_summary() -> String {
    let sess = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            "wayland".into()
        } else {
            "x11".into()
        }
    });
    let desk = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "Linux".into());
    format!("{} ({}) · Rust XRandR/ARGB + Wayland/D-Bus 兼容", desk, sess.to_uppercase())
}
