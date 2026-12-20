#![allow(non_snake_case, non_camel_case_types)]

use std::ffi::{c_char, c_void, CString};
use std::fs;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::animator::SmoothMaskAnimator;
use crate::config::{EscHoldAction, HotkeyBinding, MaskMode, MonitorScope, TintPreset};
use crate::hud::{render_studio_hud, HudAndEmergencyController, HudFrame, HUD_HEIGHT, HUD_WIDTH};
use crate::platform::{build_spotlight_lut, render_spotlight_buffer, BackendCommand, MonitorDesc, SharedEngineState};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
    fn objc_allocateClassPair(superclass: *mut c_void, name: *const c_char, extra_bytes: usize) -> *mut c_void;
    fn objc_registerClassPair(cls: *mut c_void);
    fn class_addMethod(cls: *mut c_void, sel: *mut c_void, imp: *const c_void, types: *const c_char) -> bool;
}

#[link(name = "System")]
extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGGetActiveDisplayList(max_displays: u32, active_displays: *mut u32, display_count: *mut u32) -> i32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGMainDisplayID() -> u32;
    fn CGEventSourceKeyState(state_id: i32, key: u16) -> bool;
    fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> f64;
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventGetLocation(event: *const c_void) -> CGPoint;
    fn CGDisplayHideCursor(display: u32) -> i32;
    fn CGDisplayShowCursor(display: u32) -> i32;
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(space: *mut c_void);
    fn CGDataProviderCreateWithData(
        info: *mut c_void,
        data: *const c_void,
        size: usize,
        release_data: Option<extern "C" fn(*mut c_void, *const c_void, usize)>,
    ) -> *mut c_void;
    fn CGDataProviderRelease(provider: *mut c_void);
    fn CGImageCreate(
        width: usize,
        height: usize,
        bits_per_component: usize,
        bits_per_pixel: usize,
        bytes_per_row: usize,
        space: *mut c_void,
        bitmap_info: u32,
        provider: *mut c_void,
        decode: *const f64,
        should_interpolate: bool,
        intent: i32,
    ) -> *mut c_void;
    fn CGImageRelease(image: *mut c_void);
    fn CFRelease(cf: *const c_void);
}

static MENU_CONTEXT: OnceLock<(Arc<SharedEngineState>, mpsc::Sender<BackendCommand>)> = OnceLock::new();
static MAC_STATUS_ITEM: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

extern "C" fn dispatch_trampoline(ctx: *mut c_void) {
    if !ctx.is_null() {
        let f = unsafe { Box::from_raw(ctx as *mut Box<dyn FnOnce() + Send>) };
        f();
    }
}

/// Safely executes AppKit / NSWindow calls on the macOS Main Thread via GCD.
fn run_on_main_thread(f: impl FnOnce() + Send + 'static) {
    let boxed: Box<Box<dyn FnOnce() + Send>> = Box::new(Box::new(f));
    let raw = Box::into_raw(boxed) as *mut c_void;
    unsafe {
        dispatch_async_f(&_dispatch_main_q as *const c_void, raw, dispatch_trampoline);
    }
}

extern "C" fn release_vec_u32(info: *mut c_void, _data: *const c_void, _size: usize) {
    if !info.is_null() {
        unsafe {
            let _ = Box::from_raw(info as *mut Vec<u32>);
        }
    }
}

unsafe fn sel(name: &str) -> *mut c_void {
    let c = CString::new(name).unwrap();
    sel_registerName(c.as_ptr())
}

unsafe fn cls(name: &str) -> *mut c_void {
    let c = CString::new(name).unwrap();
    objc_getClass(c.as_ptr())
}

unsafe fn ns_string(s: &str) -> *mut c_void {
    type MsgUtf8 = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void;
    let send: MsgUtf8 = std::mem::transmute(objc_msgSend as *const ());
    let c = CString::new(s).unwrap();
    send(cls("NSString"), sel("stringWithUTF8String:"), c.as_ptr())
}

unsafe fn create_cg_image_from_argb(pixels: Vec<u32>, width: usize, height: usize) -> *mut c_void {
    let byte_len = pixels.len() * 4;
    let boxed = Box::new(pixels);
    let data_ptr = boxed.as_ptr() as *const c_void;
    let info_ptr = Box::into_raw(boxed) as *mut c_void;
    let provider = CGDataProviderCreateWithData(info_ptr, data_ptr, byte_len, Some(release_vec_u32));
    if provider.is_null() {
        let _ = Box::from_raw(info_ptr as *mut Vec<u32>);
        return null_mut();
    }
    let cs = CGColorSpaceCreateDeviceRGB();
    // kCGImageAlphaPremultipliedFirst (2) | kCGBitmapByteOrder32Little (2 << 12 = 0x2000) => 0x2002 matches 0xAARRGGBB u32!
    let img = CGImageCreate(width, height, 8, 32, width * 4, cs, 0x2002, provider, null(), true, 0);
    CGColorSpaceRelease(cs);
    CGDataProviderRelease(provider);
    img
}

#[derive(Clone, Copy)]
struct SendPtr(*mut c_void);
unsafe impl Send for SendPtr {}
unsafe impl Sync for SendPtr {}

struct MainThreadWindows {
    overlays: Vec<(MonitorDesc, SendPtr)>,
    hud: SendPtr,
}

static MAIN_WINDOWS: OnceLock<std::sync::Mutex<MainThreadWindows>> = OnceLock::new();

unsafe fn create_ns_overlay_window(rect: CGRect, is_hud: bool) -> *mut c_void {
    type MsgAlloc = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
    type MsgInit = unsafe extern "C" fn(*mut c_void, *mut c_void, CGRect, usize, usize, bool) -> *mut c_void;
    type MsgBool = unsafe extern "C" fn(*mut c_void, *mut c_void, bool);
    type MsgI64 = unsafe extern "C" fn(*mut c_void, *mut c_void, isize);
    type MsgUsize = unsafe extern "C" fn(*mut c_void, *mut c_void, usize);
    type MsgF64 = unsafe extern "C" fn(*mut c_void, *mut c_void, f64);
    type MsgPtr = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
    type MsgVoid = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);

    let send_alloc: MsgAlloc = std::mem::transmute(objc_msgSend as *const ());
    let send_init: MsgInit = std::mem::transmute(objc_msgSend as *const ());
    let send_bool: MsgBool = std::mem::transmute(objc_msgSend as *const ());
    let send_i64: MsgI64 = std::mem::transmute(objc_msgSend as *const ());
    let send_usize: MsgUsize = std::mem::transmute(objc_msgSend as *const ());
    let send_f64: MsgF64 = std::mem::transmute(objc_msgSend as *const ());
    let send_ptr: MsgPtr = std::mem::transmute(objc_msgSend as *const ());
    let send_void: MsgVoid = std::mem::transmute(objc_msgSend as *const ());

    let raw = send_alloc(cls("NSWindow"), sel("alloc"));
    let win = send_init(raw, sel("initWithContentRect:styleMask:backing:defer:"), rect, 0, 2, false);
    send_bool(win, sel("setOpaque:"), false);
    send_bool(win, sel("setHasShadow:"), false);
    send_bool(win, sel("setIgnoresMouseEvents:"), true);
    // NSScreenSaverWindowLevel = 1000; HUD sits slightly above at 1005
    send_i64(win, sel("setLevel:"), if is_hud { 1005 } else { 1000 });
    // CanJoinAllSpaces | Stationary | IgnoresCycle | FullScreenAuxiliary
    send_usize(win, sel("setCollectionBehavior:"), (1 << 0) | (1 << 4) | (1 << 6) | (1 << 8));
    send_f64(win, sel("setAlphaValue:"), 0.0);

    let clear = send_ptr(cls("NSColor"), sel("clearColor"));
    send_void(win, sel("setBackgroundColor:"), clear);

    let view = send_ptr(win, sel("contentView"));
    if !view.is_null() {
        send_bool(view, sel("setWantsLayer:"), true);
    }
    win
}

// =========================================================================
// MACOS NATIVE MENU BAR (NSStatusBar + NSMenu)
// =========================================================================
extern "C" fn menu_action_toggle(_this: *mut c_void, _sel: *mut c_void, _sender: *mut c_void) {
    if let Some((_, tx)) = MENU_CONTEXT.get() {
        let _ = tx.send(BackendCommand::ToggleFade);
    }
}

extern "C" fn menu_action_preset_eye(_this: *mut c_void, _sel: *mut c_void, _sender: *mut c_void) {
    apply_menu_preset(MaskMode::Uniform, TintPreset::WarmAmber, 0.40);
}

extern "C" fn menu_action_preset_oled(_this: *mut c_void, _sel: *mut c_void, _sender: *mut c_void) {
    apply_menu_preset(MaskMode::Uniform, TintPreset::PureBlack, 0.72);
}

extern "C" fn menu_action_preset_spot(_this: *mut c_void, _sel: *mut c_void, _sender: *mut c_void) {
    apply_menu_preset(MaskMode::Spotlight, TintPreset::PureBlack, 0.88);
}

extern "C" fn menu_action_blackout(_this: *mut c_void, _sel: *mut c_void, _sender: *mut c_void) {
    if let Some((_, tx)) = MENU_CONTEXT.get() {
        let _ = tx.send(BackendCommand::ActivatePrivacyBlackout);
    }
}

extern "C" fn menu_action_show(_this: *mut c_void, _sel: *mut c_void, _sender: *mut c_void) {
    if let Some((state, _)) = MENU_CONTEXT.get() {
        state.main_window_visible.store(true, Ordering::Relaxed);
        state.show_main_requested.store(true, Ordering::Relaxed);
        state.request_ui_repaint();
    }
}

extern "C" fn menu_action_quit(_this: *mut c_void, _sel: *mut c_void, _sender: *mut c_void) {
    if let Some((state, tx)) = MENU_CONTEXT.get() {
        state.exit_requested.store(true, Ordering::Relaxed);
        let _ = tx.send(BackendCommand::Shutdown);
        state.request_ui_repaint();
    }
}

fn apply_menu_preset(mode: MaskMode, tint: TintPreset, op: f32) {
    if let Some((state, tx)) = MENU_CONTEXT.get() {
        {
            let mut g = state.settings.lock().unwrap();
            g.mode = mode;
            g.tint = tint;
            g.target_opacity = op;
            g.save();
        }
        if !state.is_enabled.load(Ordering::Relaxed) {
            let _ = tx.send(BackendCommand::EnableFade);
        } else {
            let _ = tx.send(BackendCommand::SyncSettings { rebind_hotkeys: false });
        }
    }
}

unsafe fn setup_macos_menu_bar_on_main() {
    type MsgPtr = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
    type MsgF64Ret = unsafe extern "C" fn(*mut c_void, *mut c_void, f64) -> *mut c_void;
    type MsgVoid = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
    type MsgInitItem = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void, *mut c_void) -> *mut c_void;
    type MsgImgInit = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, CGSize) -> *mut c_void;

    let send_ptr: MsgPtr = std::mem::transmute(objc_msgSend as *const ());
    let send_f64_ret: MsgF64Ret = std::mem::transmute(objc_msgSend as *const ());
    let send_void: MsgVoid = std::mem::transmute(objc_msgSend as *const ());
    let send_init_item: MsgInitItem = std::mem::transmute(objc_msgSend as *const ());
    let send_img_init: MsgImgInit = std::mem::transmute(objc_msgSend as *const ());

    // Register Objective-C target class for menu actions
    let target_cls_name = CString::new("WinShadeMacMenuTarget").unwrap();
    let mut target_cls = objc_getClass(target_cls_name.as_ptr());
    if target_cls.is_null() {
        target_cls = objc_allocateClassPair(cls("NSObject"), target_cls_name.as_ptr(), 0);
        let sig = CString::new("v@:@").unwrap();
        class_addMethod(target_cls, sel("toggleMask:"), menu_action_toggle as *const c_void, sig.as_ptr());
        class_addMethod(target_cls, sel("presetEye:"), menu_action_preset_eye as *const c_void, sig.as_ptr());
        class_addMethod(target_cls, sel("presetOled:"), menu_action_preset_oled as *const c_void, sig.as_ptr());
        class_addMethod(target_cls, sel("presetSpot:"), menu_action_preset_spot as *const c_void, sig.as_ptr());
        class_addMethod(target_cls, sel("blackout:"), menu_action_blackout as *const c_void, sig.as_ptr());
        class_addMethod(target_cls, sel("openPanel:"), menu_action_show as *const c_void, sig.as_ptr());
        class_addMethod(target_cls, sel("quitApp:"), menu_action_quit as *const c_void, sig.as_ptr());
        objc_registerClassPair(target_cls);
    }
    let target_obj = send_ptr(send_ptr(target_cls, sel("alloc")), sel("init"));

    let bar = send_ptr(cls("NSStatusBar"), sel("systemStatusBar"));
    let item = send_f64_ret(bar, sel("statusItemWithLength:"), -1.0); // NSVariableStatusItemLength
    MAC_STATUS_ITEM.store(item, Ordering::Relaxed);

    // Load 32x32 supersampled icon into NSStatusItem button (18x18 pt Retina)
    let btn = send_ptr(item, sel("button"));
    if !btn.is_null() {
        let raw = include_bytes!("../../assets/icon_32_rgba.bin");
        let mut argb = Vec::with_capacity(32 * 32);
        for px in raw.chunks_exact(4) {
            let a = px[3] as u32;
            let pr = (px[0] as u32 * a) / 255;
            let pg = (px[1] as u32 * a) / 255;
            let pb = (px[2] as u32 * a) / 255;
            argb.push((a << 24) | (pr << 16) | (pg << 8) | pb);
        }
        let cg = create_cg_image_from_argb(argb, 32, 32);
        if !cg.is_null() {
            let ns_img_alloc = send_ptr(cls("NSImage"), sel("alloc"));
            let ns_img = send_img_init(ns_img_alloc, sel("initWithCGImage:size:"), cg, CGSize { width: 18.0, height: 18.0 });
            send_void(btn, sel("setImage:"), ns_img);
            CGImageRelease(cg);
        } else {
            send_void(btn, sel("setTitle:"), ns_string("◐"));
        }
    }

    let menu = send_ptr(send_ptr(cls("NSMenu"), sel("alloc")), sel("init"));
    let add_entry = |title: &str, action: &str| {
        let mi = send_init_item(
            send_ptr(cls("NSMenuItem"), sel("alloc")),
            sel("initWithTitle:action:keyEquivalent:"),
            ns_string(title),
            sel(action),
            ns_string(""),
        );
        send_void(mi, sel("setTarget:"), target_obj);
        send_void(menu, sel("addItem:"), mi);
    };

    add_entry("渐变启用 / 关闭全局遮罩", "toggleMask:");
    send_void(menu, sel("addItem:"), send_ptr(cls("NSMenuItem"), sel("separatorItem")));
    add_entry("预设：夜间暖调护眼 (40%)", "presetEye:");
    add_entry("预设：OLED 纯黑省电 (72%)", "presetOled:");
    add_entry("预设：防窥聚光灯视窗 (88%)", "presetSpot:");
    add_entry("立即 100% 极暗隐私息屏锁", "blackout:");
    send_void(menu, sel("addItem:"), send_ptr(cls("NSMenuItem"), sel("separatorItem")));
    add_entry("打开 WinShade 控制面板", "openPanel:");
    add_entry("安全清除遮罩并退出", "quitApp:");

    send_void(item, sel("setMenu:"), menu);
}

unsafe fn enumerate_mac_displays() -> (Vec<MonitorDesc>, f64) {
    let mut ids = [0u32; 16];
    let mut count = 0u32;
    let main_id = CGMainDisplayID();
    let main_bounds = CGDisplayBounds(main_id);
    let primary_h = main_bounds.size.height.max(600.0);
    let mut out = Vec::new();
    if CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut count) == 0 {
        for (i, &id) in ids[..count as usize].iter().enumerate() {
            let b = CGDisplayBounds(id);
            out.push(MonitorDesc {
                index: i + 1,
                is_primary: id == main_id,
                x: b.origin.x as i32,
                y: b.origin.y as i32,
                width: b.size.width as i32,
                height: b.size.height as i32,
                scale_percent: 200,
            });
        }
    }
    (out, primary_h)
}

unsafe fn poll_macos_cursor() -> CGPoint {
    let ev = CGEventCreate(null());
    if ev.is_null() {
        return CGPoint::default();
    }
    let pt = CGEventGetLocation(ev);
    CFRelease(ev);
    pt
}

/// Checks if a HotkeyBinding is physically depressed via Quartz HID state (no Accessibility dialog required!).
unsafe fn is_binding_pressed_macos(b: &HotkeyBinding) -> bool {
    if !b.is_configured() {
        return false;
    }
    let Some(vk) = b.to_macos_vk() else {
        return false;
    };
    if !CGEventSourceKeyState(1, vk) {
        return false;
    }
    let ctrl = CGEventSourceKeyState(1, 0x3B) || CGEventSourceKeyState(1, 0x3E);
    let alt = CGEventSourceKeyState(1, 0x3A) || CGEventSourceKeyState(1, 0x3D);
    let shift = CGEventSourceKeyState(1, 0x38) || CGEventSourceKeyState(1, 0x3C);
    let meta = CGEventSourceKeyState(1, 0x37) || CGEventSourceKeyState(1, 0x36);

    ctrl == b.ctrl && alt == b.alt && shift == b.shift && meta == b.meta
}

fn dispatch_macos_sharing_type(exclude_from_capture: bool, state: &Arc<SharedEngineState>) {
    state
        .capture_exclusion_active
        .store(exclude_from_capture, Ordering::Relaxed);
    let sharing_type: usize = if exclude_from_capture { 0 } else { 1 }; // NSWindowSharingNone = 0, ReadOnly = 1
    run_on_main_thread(move || unsafe {
        let Some(store) = MAIN_WINDOWS.get() else { return };
        let Ok(guard) = store.lock() else { return };
        type MsgUsize = unsafe extern "C" fn(*mut c_void, *mut c_void, usize);
        let send_usize: MsgUsize = std::mem::transmute(objc_msgSend as *const ());
        for (_, sp) in &guard.overlays {
            if !sp.0.is_null() {
                send_usize(sp.0, sel("setSharingType:"), sharing_type);
            }
        }
        if !guard.hud.0.is_null() {
            send_usize(guard.hud.0, sel("setSharingType:"), sharing_type);
        }
    });
}

fn dispatch_hud_frame(frame_opt: Option<&HudFrame>) {
    let buf_opt = frame_opt.map(|frame| {
        let mut buf = vec![0u32; (HUD_WIDTH * HUD_HEIGHT) as usize];
        render_studio_hud(&mut buf, frame);
        buf
    });

    run_on_main_thread(move || unsafe {
        let Some(store) = MAIN_WINDOWS.get() else { return };
        let Ok(guard) = store.lock() else { return };
        let hud = guard.hud.0;
        if hud.is_null() {
            return;
        }
        type MsgVoid = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
        type MsgPtr = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
        type MsgF64 = unsafe extern "C" fn(*mut c_void, *mut c_void, f64);
        let send_void: MsgVoid = std::mem::transmute(objc_msgSend as *const ());
        let send_ptr: MsgPtr = std::mem::transmute(objc_msgSend as *const ());
        let send_f64: MsgF64 = std::mem::transmute(objc_msgSend as *const ());

        if let Some(pixels) = buf_opt {
            let cg = create_cg_image_from_argb(pixels, HUD_WIDTH as usize, HUD_HEIGHT as usize);
            if !cg.is_null() {
                let view = send_ptr(hud, sel("contentView"));
                let layer = if !view.is_null() { send_ptr(view, sel("layer")) } else { null_mut() };
                if !layer.is_null() {
                    send_void(layer, sel("setContents:"), cg);
                }
                CGImageRelease(cg);
            }
            send_f64(hud, sel("setAlphaValue:"), 1.0);
            send_void(hud, sel("orderFrontRegardless"), null_mut());
        } else {
            send_void(hud, sel("orderOut:"), null_mut());
        }
    });
}

pub fn spawn(state: Arc<SharedEngineState>, tx: mpsc::Sender<BackendCommand>, rx: mpsc::Receiver<BackendCommand>) {
    let _ = MENU_CONTEXT.set((state.clone(), tx.clone()));

    let (displays, primary_h) = unsafe { enumerate_mac_displays() };
    if let Ok(mut m) = state.monitors.lock() {
        *m = displays.clone();
    }

    // Create all NSWindows and NSStatusItem strictly on the macOS AppKit Main Thread
    let displays_for_main = displays.clone();
    run_on_main_thread(move || unsafe {
        setup_macos_menu_bar_on_main();
        let mut overlays = Vec::with_capacity(displays_for_main.len());
        let mut hud_rect = CGRect {
            origin: CGPoint { x: 400.0, y: 120.0 },
            size: CGSize { width: HUD_WIDTH as f64, height: HUD_HEIGHT as f64 },
        };
        for d in displays_for_main {
            // Convert CG top-left origin -> AppKit bottom-left origin
            let ak_y = primary_h - (d.y as f64 + d.height as f64);
            let rect = CGRect {
                origin: CGPoint { x: d.x as f64, y: ak_y },
                size: CGSize { width: d.width as f64, height: d.height as f64 },
            };
            if d.is_primary {
                hud_rect = CGRect {
                    origin: CGPoint {
                        x: d.x as f64 + (d.width as f64 - HUD_WIDTH as f64) * 0.5,
                        y: ak_y + 72.0,
                    },
                    size: CGSize { width: HUD_WIDTH as f64, height: HUD_HEIGHT as f64 },
                };
            }
            let win = create_ns_overlay_window(rect, false);
            overlays.push((d, SendPtr(win)));
        }
        let hud = create_ns_overlay_window(hud_rect, true);
        let _ = MAIN_WINDOWS.set(std::sync::Mutex::new(MainThreadWindows {
            overlays,
            hud: SendPtr(hud),
        }));
    });

    std::thread::Builder::new()
        .name("winshade-macos-compositor".into())
        .spawn(move || unsafe {
            state.esc_hook_ready.store(true, Ordering::Relaxed);
            if let Ok(mut hk) = state.hotkey_status.lock() {
                *hk = [true; 4];
            }

            let init_cfg = state.settings.lock().unwrap().clone();
            dispatch_macos_sharing_type(init_cfg.exclude_from_capture, &state);
            let mut animator = SmoothMaskAnimator::new(init_cfg.tint.rgb_f32(), init_cfg.spotlight_radius as f32);
            let mut hud_ctrl = HudAndEmergencyController::new();
            let mut lut = [0u32; 1024];

            let mut hud_visible_now = false;
            let mut cursor_hidden = false;
            let mut enabled_by_idle = false;
            let mut prev_hk = [false; 4];
            let mut last_hk_fire = Instant::now() - Duration::from_secs(1);

            loop {
                let active_spotlight = state.is_enabled.load(Ordering::Relaxed)
                    && state.settings.lock().unwrap().mode == MaskMode::Spotlight
                    && animator.current_opacity > 0.002;
                let wait = if animator.is_animating() || active_spotlight || hud_visible_now {
                    Duration::from_millis(12)
                } else {
                    Duration::from_millis(35)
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
                            let cfg = state.settings.lock().unwrap().clone();
                            dispatch_macos_sharing_type(cfg.exclude_from_capture, &state);
                            if state.is_enabled.load(Ordering::Relaxed) {
                                animator.set_concentration_target(
                                    cfg.effective_target_opacity(),
                                    cfg.tint.rgb_f32(),
                                    cfg.spotlight_radius as f32,
                                    cfg.concentration_fade_ms,
                                );
                            }
                        }
                        BackendCommand::PreviewEscHud => {
                            let will_exit = state.settings.lock().unwrap().esc_action == EscHoldAction::ExitApplication;
                            hud_ctrl.start_preview_demo(will_exit);
                        }
                        BackendCommand::Shutdown => break,
                    }
                }

                // 1. Poll Global Hotkeys via Quartz HID state (zero Accessibility permission prompts!)
                if !state.is_recording_shortcut.load(Ordering::Relaxed) {
                    let mut cfg = state.settings.lock().unwrap().clone();
                    let cur = [
                        is_binding_pressed_macos(&cfg.toggle_hotkey),
                        is_binding_pressed_macos(&cfg.increase_opacity_hotkey),
                        is_binding_pressed_macos(&cfg.decrease_opacity_hotkey),
                        is_binding_pressed_macos(&cfg.privacy_blackout_hotkey),
                    ];
                    if last_hk_fire.elapsed() > Duration::from_millis(200) {
                        let cap_sub = if cfg.exclude_from_capture {
                            "对远程桌面与截图工具已隐身"
                        } else {
                            "当前遮罩同步覆盖录屏与共享"
                        };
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
                                if next {
                                    hud_ctrl.show_brief_osd("全局屏幕遮罩已启用", cap_sub, Some(cfg.effective_target_opacity() * 100.0));
                                } else {
                                    hud_ctrl.show_brief_osd("全局屏幕遮罩已关闭", "屏幕亮度已恢复正常", None);
                                }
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
                                hud_ctrl.show_brief_osd("遮罩浓度平滑提升", cap_sub, Some(cfg.effective_target_opacity() * 100.0));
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
                                hud_ctrl.show_brief_osd("遮罩浓度平滑降低", cap_sub, Some(cfg.effective_target_opacity() * 100.0));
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

                // 2. Unified Smooth ESC Emergency Exit & Studio HUD State Machine
                let esc_down = CGEventSourceKeyState(1, 0x35);
                let cfg_snap = state.settings.lock().unwrap().clone();
                let mask_active = state.is_enabled.load(Ordering::Relaxed) || animator.current_opacity > 0.01;
                let (esc_out, hud_frame) = hud_ctrl.tick(
                    esc_down,
                    state.is_recording_shortcut.load(Ordering::Relaxed),
                    mask_active,
                    cfg_snap.esc_only_when_active,
                    cfg_snap.esc_hold_seconds,
                    cfg_snap.esc_action,
                    cfg_snap.show_esc_countdown_hud,
                );
                state.set_esc_hold_progress(esc_out.progress_0_to_1);

                if esc_out.trigger_disable_overlays {
                    state.is_enabled.store(false, Ordering::Relaxed);
                    enabled_by_idle = false;
                    animator.begin_toggle_fade(0.0, cfg_snap.tint.rgb_f32(), cfg_snap.spotlight_radius as f32, 240);
                    state.request_ui_repaint();
                }

                if let Some(frame) = hud_frame {
                    dispatch_hud_frame(Some(&frame));
                    hud_visible_now = true;
                } else if hud_visible_now {
                    dispatch_hud_frame(None);
                    hud_visible_now = false;
                }

                if esc_out.trigger_shutdown_app {
                    state.exit_requested.store(true, Ordering::Relaxed);
                    state.request_ui_repaint();
                    break;
                }

                // 3. macOS Idle Auto-Dim
                let (idle_mins, wake_on_in) = {
                    let g = state.settings.lock().unwrap();
                    (g.idle_auto_enable_minutes, g.wake_from_idle_on_input)
                };
                if idle_mins > 0 {
                    let idle_sec = CGEventSourceSecondsSinceLastEventType(1, !0u32);
                    let enabled = state.is_enabled.load(Ordering::Relaxed);
                    if !enabled && idle_sec >= (idle_mins as f64 * 60.0) {
                        enabled_by_idle = true;
                        state.is_enabled.store(true, Ordering::Relaxed);
                        let cfg = state.settings.lock().unwrap().clone();
                        animator.begin_toggle_fade(cfg.effective_target_opacity(), cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, 850);
                    } else if enabled && enabled_by_idle && wake_on_in && idle_sec < 1.0 {
                        enabled_by_idle = false;
                        state.is_enabled.store(false, Ordering::Relaxed);
                        let cfg = state.settings.lock().unwrap().clone();
                        animator.begin_toggle_fade(0.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, 280);
                    }
                }

                // 4. Advance Animator & Push Main-Thread NSWindow / CGImage Frame
                if animator.is_animating() || active_spotlight {
                    animator.step();
                    let op = animator.current_opacity;
                    let rgb = animator.current_rgb;
                    let rad = animator.current_radius;
                    state.set_live_opacity(op);
                    state.set_live_rgb(rgb);

                    let cfg = state.settings.lock().unwrap().clone();
                    let enabled = state.is_enabled.load(Ordering::Relaxed);
                    let dragging = state.is_dragging_slider.load(Ordering::Relaxed);
                    let block = enabled && cfg.mode == MaskMode::PrivacyLock && cfg.block_input_in_privacy_lock && !dragging;

                    if block && !cursor_hidden {
                        CGDisplayHideCursor(0);
                        cursor_hidden = true;
                    } else if !block && cursor_hidden {
                        CGDisplayShowCursor(0);
                        cursor_hidden = false;
                    }

                    let is_spot = cfg.mode == MaskMode::Spotlight;
                    let cursor = if is_spot { poll_macos_cursor() } else { CGPoint::default() };
                    let outer_px = if is_spot && op > 0.002 {
                        build_spotlight_lut(op, rgb, &mut lut)
                    } else {
                        0
                    };
                    let lut_copy = lut;
                    let mon_target = cfg.monitor_target;

                    // Pre-render half-res Spotlight buffer off main thread (super crisp bilinear CALayer scale!)
                    let mut spot_frames: Vec<Option<(Vec<u32>, usize, usize)>> = Vec::new();
                    if is_spot && op > 0.002 {
                        for d in &displays {
                            let sw = (d.width / 2).max(16);
                            let sh = (d.height / 2).max(16);
                            let mut buf = vec![0u32; (sw * sh) as usize];
                            let lcx = ((cursor.x as i32) - d.x) / 2;
                            let lcy = ((cursor.y as i32) - d.y) / 2;
                            render_spotlight_buffer(&mut buf, sw, sh, lcx, lcy, (rad * 0.5).round() as i32, &lut_copy, outer_px);
                            spot_frames.push(Some((buf, sw as usize, sh as usize)));
                        }
                    }

                    run_on_main_thread(move || {
                        let Some(store) = MAIN_WINDOWS.get() else { return };
                        let Ok(guard) = store.lock() else { return };

                        type MsgVoid = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
                        type MsgBool = unsafe extern "C" fn(*mut c_void, *mut c_void, bool);
                        type MsgF64 = unsafe extern "C" fn(*mut c_void, *mut c_void, f64);
                        type MsgPtr = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
                        type MsgColor = unsafe extern "C" fn(*mut c_void, *mut c_void, f64, f64, f64, f64) -> *mut c_void;

                        let send_void: MsgVoid = std::mem::transmute(objc_msgSend as *const ());
                        let send_bool: MsgBool = std::mem::transmute(objc_msgSend as *const ());
                        let send_f64: MsgF64 = std::mem::transmute(objc_msgSend as *const ());
                        let send_ptr: MsgPtr = std::mem::transmute(objc_msgSend as *const ());
                        let send_color: MsgColor = std::mem::transmute(objc_msgSend as *const ());

                        let total = guard.overlays.len();
                        let mut frames_iter = spot_frames.into_iter();
                        for (desc, sp) in &guard.overlays {
                            let win = sp.0;
                            let maybe_frame = frames_iter.next().flatten();
                            let cover = if total <= 1 {
                                true
                            } else {
                                match mon_target {
                                    MonitorScope::AllMonitors => true,
                                    MonitorScope::PrimaryOnly => desc.is_primary,
                                    MonitorScope::SecondaryOnly => !desc.is_primary,
                                }
                            };

                            if !cover || op <= 0.002 {
                                send_void(win, sel("orderOut:"), null_mut());
                                continue;
                            }

                            let view = send_ptr(win, sel("contentView"));
                            let layer = if !view.is_null() { send_ptr(view, sel("layer")) } else { null_mut() };

                            if is_spot {
                                if let Some((buf, sw, sh)) = maybe_frame {
                                    let clear = send_ptr(cls("NSColor"), sel("clearColor"));
                                    send_void(win, sel("setBackgroundColor:"), clear);
                                    let cg = create_cg_image_from_argb(buf, sw, sh);
                                    if !cg.is_null() && !layer.is_null() {
                                        send_void(layer, sel("setContents:"), cg);
                                        CGImageRelease(cg);
                                    }
                                    send_bool(win, sel("setIgnoresMouseEvents:"), true);
                                    send_f64(win, sel("setAlphaValue:"), 1.0);
                                    send_void(win, sel("orderFrontRegardless"), null_mut());
                                }
                            } else {
                                if !layer.is_null() {
                                    send_void(layer, sel("setContents:"), null_mut());
                                }
                                let col = send_color(
                                    cls("NSColor"),
                                    sel("colorWithSRGBRed:green:blue:alpha:"),
                                    (rgb[0] / 255.0) as f64,
                                    (rgb[1] / 255.0) as f64,
                                    (rgb[2] / 255.0) as f64,
                                    1.0,
                                );
                                send_void(win, sel("setBackgroundColor:"), col);
                                send_bool(win, sel("setIgnoresMouseEvents:"), !block);
                                send_f64(win, sel("setAlphaValue:"), op as f64);
                                send_void(win, sel("orderFrontRegardless"), null_mut());
                            }
                        }
                    });
                    state.request_ui_repaint();
                }
            }

            if cursor_hidden {
                CGDisplayShowCursor(0);
            }
            run_on_main_thread(|| {
                if let Some(store) = MAIN_WINDOWS.get() {
                    if let Ok(guard) = store.lock() {
                        type MsgVoid = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
                        let send_void: MsgVoid = std::mem::transmute(objc_msgSend as *const ());
                        for (_, sp) in &guard.overlays {
                            send_void(sp.0, sel("orderOut:"), null_mut());
                        }
                        send_void(guard.hud.0, sel("orderOut:"), null_mut());
                    }
                }
            });
        })
        .expect("Failed to spawn macOS compositor");
}

fn plist_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join("Library").join("LaunchAgents").join("com.winshade.rust.plist")
}

pub fn is_macos_dark_mode() -> bool {
    if let Ok(out) = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleInterfaceStyle"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            return s.trim().eq_ignore_ascii_case("Dark");
        }
        return false; // AppleInterfaceStyle key is absent when macOS is in Light mode
    }
    true
}

pub fn is_autostart_enabled() -> bool {
    plist_path().exists()
}

pub fn set_autostart_enabled(enable: bool) -> bool {
    let path = plist_path();
    if enable {
        if let Ok(exe) = std::env::current_exe() {
            let _ = fs::create_dir_all(path.parent().unwrap());
            let xml = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>com.winshade.rust</string>
<key>ProgramArguments</key><array><string>{}</string><string>--minimized</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>"#,
                exe.display()
            );
            return fs::write(path, xml).is_ok();
        }
        false
    } else {
        let _ = fs::remove_file(path);
        true
    }
}

pub fn environment_summary() -> String {
    "macOS Quartz/AppKit 主线程安全合成 · 菜单栏常驻 · 免权限热键与 ESC".to_string()
}
