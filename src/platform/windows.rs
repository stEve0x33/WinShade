#![allow(non_snake_case, non_camel_case_types, clippy::upper_case_acronyms)]

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc};

use crate::animator::SmoothMaskAnimator;
use crate::config::{AppSettings, HotkeyAction, HotkeyBinding, MaskMode, MonitorScope, TintPreset};
use crate::hud::{render_studio_hud, HudAndEmergencyController, HudFrame, HUD_HEIGHT, HUD_WIDTH};
use crate::platform::{build_spotlight_lut, render_spotlight_buffer, BackendCommand, MonitorDesc, SharedEngineState};

type HWND = isize;
type HINSTANCE = isize;
type HICON = isize;
type HCURSOR = isize;
type HBRUSH = isize;
type HDC = isize;
type HBITMAP = isize;
type HGDIOBJ = isize;
type HMENU = isize;
type HHOOK = isize;
type HMONITOR = isize;
type HKEY = isize;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;
type BOOL = i32;

const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_TRANSPARENT: isize = 0x0000_0020;
const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
const WS_EX_TOPMOST: isize = 0x0000_0008;
const WS_EX_LAYERED: isize = 0x0008_0000;
const WS_EX_NOACTIVATE: isize = 0x0800_0000;

const GWL_EXSTYLE: i32 = -20;
const LWA_ALPHA: u32 = 0x02;
const ULW_ALPHA: u32 = 0x02;
const AC_SRC_OVER: u8 = 0x00;
const AC_SRC_ALPHA: u8 = 0x01;

const HWND_TOPMOST: HWND = -1;
const HWND_NOTOPMOST: HWND = -2;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_SHOWWINDOW: u32 = 0x0040;

const SW_HIDE: i32 = 0;
const SW_RESTORE: i32 = 9;
const SW_SHOW: i32 = 5;

const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETCURSOR: u32 = 0x0020;
const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_KEYDOWN: usize = 0x0100;
const WM_KEYUP: usize = 0x0101;
const WM_SYSKEYDOWN: usize = 0x0104;
const WM_SYSKEYUP: usize = 0x0105;
const WM_TIMER: u32 = 0x0113;
const WM_LBUTTONUP: isize = 0x0202;
const WM_LBUTTONDBLCLK: isize = 0x0203;
const WM_RBUTTONUP: isize = 0x0205;
const WM_CONTEXTMENU: isize = 0x007B;
const WM_HOTKEY: u32 = 0x0312;
const WM_APP_WAKE: u32 = 0x8000 + 10;
const WM_APP_TRAY: u32 = 0x8000 + 42;

const WH_KEYBOARD_LL: i32 = 13;
const VK_ESCAPE: i32 = 0x1B;

const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_WIN: u32 = 0x0008;
const MOD_NOREPEAT: u32 = 0x4000;

const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
const DWMWCP_DONOTROUND: i32 = 1;
const DWMWCP_ROUND: i32 = 2;
const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
const DWMSBT_MAINWINDOW: i32 = 2;

const NIM_ADD: u32 = 0x00;
const NIM_MODIFY: u32 = 0x01;
const NIM_DELETE: u32 = 0x02;
const NIF_MESSAGE: u32 = 0x01;
const NIF_ICON: u32 = 0x02;
const NIF_TIP: u32 = 0x04;

const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_RETURNCMD: u32 = 0x0100;
const TPM_NONOTIFY: u32 = 0x0080;
const TPM_BOTTOMALIGN: u32 = 0x0020;
const MF_STRING: u32 = 0x0000;
const MF_SEPARATOR: u32 = 0x0800;

const WDA_NONE: u32 = 0x0000_0000;
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x0000_0011;

const TIMER_ANIM_ID: usize = 1;
const TIMER_WATCHDOG_ID: usize = 2;

const HKEY_CURRENT_USER: HKEY = -2147483647i32 as isize;
const KEY_READ: u32 = 0x20019;
const KEY_WRITE: u32 = 0x20006;
const REG_SZ: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SIZE {
    cx: i32,
    cy: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct WNDCLASSEXW {
    cbSize: u32,
    style: u32,
    lpfnWndProc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    cbClsExtra: i32,
    cbWndExtra: i32,
    hInstance: HINSTANCE,
    hIcon: HICON,
    hCursor: HCURSOR,
    hbrBackground: HBRUSH,
    lpszMenuName: *const u16,
    lpszClassName: *const u16,
    hIconSm: HICON,
}

#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: u32,
    wParam: WPARAM,
    lParam: LPARAM,
    time: u32,
    pt: POINT,
}

#[repr(C)]
struct MONITORINFOEXW {
    cbSize: u32,
    rcMonitor: RECT,
    rcWork: RECT,
    dwFlags: u32,
    szDevice: [u16; 32],
}

#[repr(C)]
struct KBDLLHOOKSTRUCT {
    vkCode: u32,
    scanCode: u32,
    flags: u32,
    time: u32,
    dwExtraInfo: usize,
}

#[repr(C)]
struct LASTINPUTINFO {
    cbSize: u32,
    dwTime: u32,
}

#[repr(C)]
struct BLENDFUNCTION {
    BlendOp: u8,
    BlendFlags: u8,
    SourceConstantAlpha: u8,
    AlphaFormat: u8,
}

#[repr(C)]
struct BITMAPINFOHEADER {
    biSize: u32,
    biWidth: i32,
    biHeight: i32,
    biPlanes: u16,
    biBitCount: u16,
    biCompression: u32,
    biSizeImage: u32,
    biXPelsPerMeter: i32,
    biYPelsPerMeter: i32,
    biClrUsed: u32,
    biClrImportant: u32,
}

#[repr(C)]
struct ICONINFO {
    fIcon: BOOL,
    xHotspot: u32,
    yHotspot: u32,
    hbmMask: HBITMAP,
    hbmColor: HBITMAP,
}

#[repr(C)]
struct NOTIFYICONDATAW {
    cbSize: u32,
    hWnd: HWND,
    uID: u32,
    uFlags: u32,
    uCallbackMessage: u32,
    hIcon: HICON,
    szTip: [u16; 128],
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lpModuleName: *const u16) -> HINSTANCE;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentProcess() -> isize;
    fn SetProcessWorkingSetSize(hProcess: isize, dwMinimumWorkingSetSize: isize, dwMaximumWorkingSetSize: isize) -> BOOL;
    fn GetTickCount() -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> u16;
    fn CreateWindowExW(
        dwExStyle: u32,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: u32,
        X: i32,
        Y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: HMENU,
        hInstance: HINSTANCE,
        lpParam: *const c_void,
    ) -> HWND;
    fn DestroyWindow(hWnd: HWND) -> BOOL;
    fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> BOOL;
    fn DefWindowProcW(hWnd: HWND, Msg: u32, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    fn GetMessageW(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: u32, wMsgFilterMax: u32) -> BOOL;
    fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    fn PostMessageW(hWnd: HWND, Msg: u32, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    fn PostQuitMessage(nExitCode: i32);
    fn SetTimer(hWnd: HWND, nIDEvent: usize, uElapse: u32, lpTimerFunc: usize) -> usize;
    fn KillTimer(hWnd: HWND, uIDEvent: usize) -> BOOL;
    fn GetWindowLongPtrW(hWnd: HWND, nIndex: i32) -> isize;
    fn SetWindowLongPtrW(hWnd: HWND, nIndex: i32, dwNewLong: isize) -> isize;
    fn SetLayeredWindowAttributes(hwnd: HWND, crKey: u32, bAlpha: u8, dwFlags: u32) -> BOOL;
    fn SetWindowDisplayAffinity(hWnd: HWND, dwAffinity: u32) -> BOOL;
    fn GetWindowDisplayAffinity(hWnd: HWND, pdwAffinity: *mut u32) -> BOOL;
    fn UpdateLayeredWindow(
        hWnd: HWND,
        hdcDst: HDC,
        pptDst: *const POINT,
        psize: *const SIZE,
        hdcSrc: HDC,
        pptSrc: *const POINT,
        crKey: u32,
        pblend: *const BLENDFUNCTION,
        dwFlags: u32,
    ) -> BOOL;
    fn SetWindowPos(hWnd: HWND, hWndInsertAfter: HWND, X: i32, Y: i32, cx: i32, cy: i32, uFlags: u32) -> BOOL;
    fn InvalidateRect(hWnd: HWND, lpRect: *const RECT, bErase: BOOL) -> BOOL;
    fn GetClientRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    fn FillRect(hDC: HDC, lprc: *const RECT, hbr: HBRUSH) -> i32;
    fn SetCursor(hCursor: HCURSOR) -> HCURSOR;
    fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: usize) -> HCURSOR;
    fn GetCursorPos(lpPoint: *mut POINT) -> BOOL;
    fn GetAsyncKeyState(vKey: i32) -> i16;
    fn GetLastInputInfo(plii: *mut LASTINPUTINFO) -> BOOL;
    fn RegisterHotKey(hWnd: HWND, id: i32, fsModifiers: u32, vk: u32) -> BOOL;
    fn UnregisterHotKey(hWnd: HWND, id: i32) -> BOOL;
    fn SetWindowsHookExW(
        idHook: i32,
        lpfn: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
        hmod: HINSTANCE,
        dwThreadId: u32,
    ) -> HHOOK;
    fn UnhookWindowsHookEx(hhk: HHOOK) -> BOOL;
    fn CallNextHookEx(hhk: HHOOK, nCode: i32, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    fn EnumDisplayMonitors(
        hdc: HDC,
        lprcClip: *const RECT,
        lpfnEnum: unsafe extern "system" fn(HMONITOR, HDC, *mut RECT, LPARAM) -> BOOL,
        dwData: LPARAM,
    ) -> BOOL;
    fn GetMonitorInfoW(hMonitor: HMONITOR, lpmi: *mut MONITORINFOEXW) -> BOOL;
    fn GetDC(hWnd: HWND) -> HDC;
    fn ReleaseDC(hWnd: HWND, hDC: HDC) -> i32;
    fn CreateIconIndirect(piconinfo: *const ICONINFO) -> HICON;
    fn DestroyIcon(hIcon: HICON) -> BOOL;
    fn CreatePopupMenu() -> HMENU;
    fn AppendMenuW(hMenu: HMENU, uFlags: u32, uIDNewItem: usize, lpNewItem: *const u16) -> BOOL;
    fn TrackPopupMenu(hMenu: HMENU, uFlags: u32, x: i32, y: i32, nReserved: i32, hWnd: HWND, prcRect: *const RECT) -> i32;
    fn DestroyMenu(hMenu: HMENU) -> BOOL;
    fn SetForegroundWindow(hWnd: HWND) -> BOOL;
    fn EnumWindows(lpEnumFunc: unsafe extern "system" fn(HWND, LPARAM) -> BOOL, lParam: LPARAM) -> BOOL;
    fn GetWindowThreadProcessId(hWnd: HWND, lpdwProcessId: *mut u32) -> u32;
    fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: i32) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: u32) -> HBRUSH;
    fn DeleteObject(ho: HGDIOBJ) -> BOOL;
    fn CreateCompatibleDC(hdc: HDC) -> HDC;
    fn DeleteDC(hdc: HDC) -> BOOL;
    fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
    fn CreateDIBSection(
        hdc: HDC,
        pbmi: *const BITMAPINFOHEADER,
        usage: u32,
        ppvBits: *mut *mut u32,
        hSection: isize,
        offset: u32,
    ) -> HBITMAP;
    fn CreateBitmap(nWidth: i32, nHeight: i32, nPlanes: u32, nBitCount: u32, lpBits: *const c_void) -> HBITMAP;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(hwnd: HWND, dwAttribute: u32, pvAttribute: *const c_void, cbAttribute: u32) -> i32;
}

#[link(name = "shcore")]
extern "system" {
    fn GetDpiForMonitor(hmonitor: HMONITOR, dpiType: i32, dpiX: *mut u32, dpiY: *mut u32) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(dwMessage: u32, lpData: *const NOTIFYICONDATAW) -> BOOL;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(hKey: HKEY, lpSubKey: *const u16, ulOptions: u32, samDesired: u32, phkResult: *mut HKEY) -> i32;
    fn RegQueryValueExW(
        hKey: HKEY,
        lpValueName: *const u16,
        lpReserved: *const u32,
        lpType: *mut u32,
        lpData: *mut u8,
        lpcbData: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        hKey: HKEY,
        lpValueName: *const u16,
        Reserved: u32,
        dwType: u32,
        lpData: *const u8,
        cbData: u32,
    ) -> i32;
    fn RegDeleteValueW(hKey: HKEY, lpValueName: *const u16) -> i32;
    fn RegCloseKey(hKey: HKEY) -> i32;
}

static MSG_HWND: AtomicIsize = AtomicIsize::new(0);
static CONTROL_HWND: AtomicIsize = AtomicIsize::new(0);
static HOOK_ESC_DOWN: AtomicBool = AtomicBool::new(false);
static TRAY_CLICK_KIND: AtomicIsize = AtomicIsize::new(0);

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn post_wakeup() {
    let hwnd = MSG_HWND.load(Ordering::Relaxed);
    if hwnd != 0 {
        unsafe {
            PostMessageW(hwnd, WM_APP_WAKE, 0, 0);
        }
    }
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        if kb.vkCode == VK_ESCAPE as u32 {
            if wparam == WM_KEYDOWN || wparam == WM_SYSKEYDOWN {
                HOOK_ESC_DOWN.store(true, Ordering::Relaxed);
            } else if wparam == WM_KEYUP || wparam == WM_SYSKEYUP {
                HOOK_ESC_DOWN.store(false, Ordering::Relaxed);
            }
        }
    }
    CallNextHookEx(0, code, wparam, lparam)
}

unsafe extern "system" fn overlay_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let color_and_flags = GetWindowLongPtrW(hwnd, -21); // GWLP_USERDATA stores RGB + block bit
            let colorref = (color_and_flags & 0x00FF_FFFF) as u32;
            let mut rc = RECT::default();
            GetClientRect(hwnd, &mut rc);
            let br = CreateSolidBrush(colorref);
            FillRect(wparam as HDC, &rc, br);
            DeleteObject(br);
            1
        }
        WM_SETCURSOR => {
            let userdata = GetWindowLongPtrW(hwnd, -21);
            let hide_cursor = (userdata & (1 << 25)) != 0;
            if hide_cursor {
                SetCursor(0);
                return 1;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn msg_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_APP_TRAY {
        let mouse_msg = lparam & 0xFFFF;
        if mouse_msg == WM_LBUTTONUP || mouse_msg == WM_LBUTTONDBLCLK {
            TRAY_CLICK_KIND.store(1, Ordering::Relaxed);
        } else if mouse_msg == WM_RBUTTONUP || mouse_msg == WM_CONTEXTMENU {
            TRAY_CLICK_KIND.store(2, Ordering::Relaxed);
        }
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

struct DibSurface {
    hdc: HDC,
    hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    pixels: *mut u32,
    width: i32,
    height: i32,
}

impl DibSurface {
    unsafe fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let screen_dc = GetDC(0);
        let mem_dc = CreateCompatibleDC(screen_dc);
        ReleaseDC(0, screen_dc);
        if mem_dc == 0 {
            return None;
        }

        let bmi = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // Top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            biSizeImage: (width * height * 4) as u32,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        let mut bits: *mut u32 = null_mut();
        let hbmp = CreateDIBSection(mem_dc, &bmi, 0, &mut bits, 0, 0);
        if hbmp == 0 || bits.is_null() {
            DeleteDC(mem_dc);
            return None;
        }
        let old = SelectObject(mem_dc, hbmp);
        Some(Self {
            hdc: mem_dc,
            hbmp,
            old_obj: old,
            pixels: bits,
            width,
            height,
        })
    }

    unsafe fn slice_mut(&mut self) -> &mut [u32] {
        std::slice::from_raw_parts_mut(self.pixels, (self.width * self.height) as usize)
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            if self.hdc != 0 {
                if self.old_obj != 0 {
                    SelectObject(self.hdc, self.old_obj);
                }
                if self.hbmp != 0 {
                    DeleteObject(self.hbmp);
                }
                DeleteDC(self.hdc);
            }
        }
    }
}

struct NativeMonitorSlot {
    desc: MonitorDesc,
    uniform_hwnd: HWND,
    spotlight_hwnd: HWND,
    spotlight_dib: Option<DibSurface>,
    visible_mode: u8, // 0=hidden, 1=uniform, 2=spotlight
    last_alpha: u8,
    last_colorref: u32,
    blocking_input: bool,
}

impl NativeMonitorSlot {
    unsafe fn create(hinst: HINSTANCE, cls_name: &[u16], desc: MonitorDesc) -> Self {
        let ex = (WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOPMOST) as u32;
        let uniform_hwnd = CreateWindowExW(
            ex,
            cls_name.as_ptr(),
            to_wide("").as_ptr(),
            WS_POPUP,
            desc.x,
            desc.y,
            desc.width,
            desc.height,
            0,
            0,
            hinst,
            null(),
        );
        configure_borderless_dwm(uniform_hwnd);
        SetLayeredWindowAttributes(uniform_hwnd, 0, 0, LWA_ALPHA);

        let spotlight_hwnd = CreateWindowExW(
            ex,
            cls_name.as_ptr(),
            to_wide("").as_ptr(),
            WS_POPUP,
            desc.x,
            desc.y,
            desc.width,
            desc.height,
            0,
            0,
            hinst,
            null(),
        );
        configure_borderless_dwm(spotlight_hwnd);

        Self {
            desc,
            uniform_hwnd,
            spotlight_hwnd,
            spotlight_dib: None,
            visible_mode: 0,
            last_alpha: 255, // force initial update
            last_colorref: u32::MAX,
            blocking_input: false,
        }
    }

    unsafe fn hide_all(&mut self) {
        if self.visible_mode != 0 {
            ShowWindow(self.uniform_hwnd, SW_HIDE);
            ShowWindow(self.spotlight_hwnd, SW_HIDE);
            self.set_input_block(false);
            self.visible_mode = 0;
        }
    }

    unsafe fn set_input_block(&mut self, block: bool) {
        if self.blocking_input == block {
            return;
        }
        self.blocking_input = block;
        let mut ex = GetWindowLongPtrW(self.uniform_hwnd, GWL_EXSTYLE);
        if block {
            ex &= !WS_EX_TRANSPARENT;
        } else {
            ex |= WS_EX_TRANSPARENT;
        }
        SetWindowLongPtrW(self.uniform_hwnd, GWL_EXSTYLE, ex);

        let mut userdata = GetWindowLongPtrW(self.uniform_hwnd, -21);
        if block {
            userdata |= 1 << 25;
        } else {
            userdata &= !(1 << 25);
        }
        SetWindowLongPtrW(self.uniform_hwnd, -21, userdata);

        SetWindowPos(
            self.uniform_hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }

    unsafe fn destroy(&mut self) {
        self.spotlight_dib = None;
        if self.uniform_hwnd != 0 {
            DestroyWindow(self.uniform_hwnd);
            self.uniform_hwnd = 0;
        }
        if self.spotlight_hwnd != 0 {
            DestroyWindow(self.spotlight_hwnd);
            self.spotlight_hwnd = 0;
        }
    }
}

unsafe fn configure_borderless_dwm(hwnd: HWND) {
    if hwnd == 0 {
        return;
    }
    let no_round = DWMWCP_DONOTROUND;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        &no_round as *const _ as *const c_void,
        size_of::<i32>() as u32,
    );
    let no_border = DWMWA_COLOR_NONE;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        &no_border as *const _ as *const c_void,
        size_of::<u32>() as u32,
    );
}

unsafe extern "system" fn monitor_enum_cb(hmon: HMONITOR, _hdc: HDC, _rc: *mut RECT, data: LPARAM) -> BOOL {
    let vec = &mut *(data as *mut Vec<MonitorDesc>);
    let mut mi: MONITORINFOEXW = zeroed();
    mi.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut mi) != 0 {
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = GetDpiForMonitor(hmon, 0, &mut dpi_x, &mut dpi_y);
        let scale_pct = ((dpi_x as f32 / 96.0) * 100.0).round() as u32;
        vec.push(MonitorDesc {
            index: vec.len() + 1,
            is_primary: (mi.dwFlags & 1) != 0,
            x: mi.rcMonitor.left,
            y: mi.rcMonitor.top,
            width: mi.rcMonitor.right - mi.rcMonitor.left,
            height: mi.rcMonitor.bottom - mi.rcMonitor.top,
            scale_percent: scale_pct.max(100),
        });
    }
    1
}

unsafe fn enumerate_monitors() -> Vec<MonitorDesc> {
    let mut list = Vec::with_capacity(4);
    EnumDisplayMonitors(0, null(), monitor_enum_cb, &mut list as *mut _ as LPARAM);
    list
}

unsafe fn create_tray_hicon() -> HICON {
    let raw = include_bytes!("../../assets/icon_32_rgba.bin");
    if let Some(mut dib) = DibSurface::new(32, 32) {
        let dst = dib.slice_mut();
        for (i, px) in raw.chunks_exact(4).enumerate() {
            let a = px[3] as u32;
            let r = ((px[0] as u32 * a) / 255) & 0xFF;
            let g = ((px[1] as u32 * a) / 255) & 0xFF;
            let b = ((px[2] as u32 * a) / 255) & 0xFF;
            dst[i] = (a << 24) | (r << 16) | (g << 8) | b;
        }
        let mask_bmp = CreateBitmap(32, 32, 1, 1, null());
        let ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: dib.hbmp,
        };
        let icon = CreateIconIndirect(&ii);
        DeleteObject(mask_bmp);
        return icon;
    }
    0
}

unsafe fn apply_capture_affinity_all(
    slots: &[NativeMonitorSlot],
    hud_hwnd: HWND,
    exclude_from_capture: bool,
    state: &Arc<SharedEngineState>,
) {
    let affinity = if exclude_from_capture {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    let mut verified_excluded = false;
    for slot in slots {
        if slot.uniform_hwnd != 0 {
            let ok = SetWindowDisplayAffinity(slot.uniform_hwnd, affinity) != 0;
            if ok && exclude_from_capture {
                let mut current: u32 = 0;
                if GetWindowDisplayAffinity(slot.uniform_hwnd, &mut current) != 0 && current == WDA_EXCLUDEFROMCAPTURE {
                    verified_excluded = true;
                }
            }
        }
        if slot.spotlight_hwnd != 0 {
            let _ = SetWindowDisplayAffinity(slot.spotlight_hwnd, affinity);
        }
    }
    if hud_hwnd != 0 {
        let _ = SetWindowDisplayAffinity(hud_hwnd, affinity);
    }
    state
        .capture_exclusion_active
        .store(exclude_from_capture && verified_excluded, Ordering::Relaxed);
}

unsafe fn present_hud_frame(hwnd: HWND, dib: &mut DibSurface, primary: &MonitorDesc, frame: &HudFrame) {
    let w = dib.width;
    let h = dib.height;
    render_studio_hud(dib.slice_mut(), frame);

    let pos = POINT {
        x: primary.x + (primary.width - w) / 2,
        y: primary.y + primary.height - h - 68,
    };
    let sz = SIZE { cx: w, cy: h };
    let src_pt = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA,
    };

    let screen_dc = GetDC(0);
    UpdateLayeredWindow(hwnd, screen_dc, &pos, &sz, dib.hdc, &src_pt, 0, &blend, ULW_ALPHA);
    ReleaseDC(0, screen_dc);
    SetWindowPos(hwnd, HWND_TOPMOST, pos.x, pos.y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
}

pub fn spawn(state: Arc<SharedEngineState>, rx: mpsc::Receiver<BackendCommand>) {
    std::thread::Builder::new()
        .name("winshade-win32-compositor".into())
        .spawn(move || unsafe {
            run_win32_thread(state, rx);
        })
        .expect("Failed to spawn Win32 compositor thread");
}

unsafe fn run_win32_thread(state: Arc<SharedEngineState>, rx: mpsc::Receiver<BackendCommand>) {
    let hinst = GetModuleHandleW(null());
    let overlay_cls = to_wide("WinShadeRustOverlayCls");
    let msg_cls = to_wide("WinShadeRustMsgCls");

    let wc_ov = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: overlay_wnd_proc,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: 0,
        hCursor: LoadCursorW(0, 32512),
        hbrBackground: 0,
        lpszMenuName: null(),
        lpszClassName: overlay_cls.as_ptr(),
        hIconSm: 0,
    };
    RegisterClassExW(&wc_ov);

    let wc_msg = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: msg_wnd_proc,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: 0,
        hCursor: 0,
        hbrBackground: 0,
        lpszMenuName: null(),
        lpszClassName: msg_cls.as_ptr(),
        hIconSm: 0,
    };
    RegisterClassExW(&wc_msg);

    let msg_hwnd = CreateWindowExW(0, msg_cls.as_ptr(), to_wide("WinShadeMsg").as_ptr(), 0, 0, 0, 0, 0, 0, 0, hinst, null());
    MSG_HWND.store(msg_hwnd, Ordering::Relaxed);

    // Floating Studio HUD window (404x98 with soft ambient shadow)
    let hud_ex = (WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOPMOST) as u32;
    let hud_hwnd = CreateWindowExW(
        hud_ex,
        overlay_cls.as_ptr(),
        to_wide("").as_ptr(),
        WS_POPUP,
        0,
        0,
        HUD_WIDTH,
        HUD_HEIGHT,
        0,
        0,
        hinst,
        null(),
    );
    let mut hud_dib = DibSurface::new(HUD_WIDTH, HUD_HEIGHT);

    // Low-level keyboard hook for ESC
    let kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, ll_keyboard_proc, hinst, 0);
    state.esc_hook_ready.store(kb_hook != 0, Ordering::Relaxed);

    // System Tray Icon
    let tray_icon = create_tray_hicon();
    let mut nid = build_nid(msg_hwnd, tray_icon, "WinShade 幕隐 · 待命就绪");
    Shell_NotifyIconW(NIM_ADD, &nid);

    // Initial monitors, capture affinity & hotkeys
    let mut slots: Vec<NativeMonitorSlot> = enumerate_monitors()
        .into_iter()
        .map(|d| NativeMonitorSlot::create(hinst, &overlay_cls, d))
        .collect();
    sync_monitor_list(&state, &slots);

    let init_cfg = state.settings.lock().unwrap().clone();
    apply_capture_affinity_all(&slots, hud_hwnd, init_cfg.exclude_from_capture, &state);
    register_all_hotkeys(msg_hwnd, &state, &init_cfg);

    let mut animator = SmoothMaskAnimator::new(init_cfg.tint.rgb_f32(), init_cfg.spotlight_radius as f32);
    let mut hud_ctrl = HudAndEmergencyController::new();
    let mut spotlight_lut = [0u32; 1024];
    let mut anim_timer_active = false;
    let mut hud_visible_now = false;
    let mut enabled_by_idle = false;

    // 45ms lightweight watchdog for dual-engine ESC check, tray clicks & idle auto-dim
    SetTimer(msg_hwnd, TIMER_WATCHDOG_ID, 45, 0);

    let mut msg: MSG = zeroed();
    while GetMessageW(&mut msg, 0, 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);

        // 1. Handle Tray Icon Clicks
        let tray_ev = TRAY_CLICK_KIND.swap(0, Ordering::Relaxed);
        if tray_ev == 1 {
            restore_control_window(&state);
        } else if tray_ev == 2 {
            handle_tray_context_menu(msg_hwnd, &state, &mut animator);
            ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
        }

        // 2. Handle Hotkeys & Display changes
        if msg.message == WM_HOTKEY && !state.is_recording_shortcut.load(Ordering::Relaxed) {
            handle_hotkey_id(msg.wParam as i32, &state, &mut animator, &mut hud_ctrl);
            ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
        } else if msg.message == WM_DISPLAYCHANGE {
            for s in &mut slots {
                s.destroy();
            }
            slots = enumerate_monitors()
                .into_iter()
                .map(|d| NativeMonitorSlot::create(hinst, &overlay_cls, d))
                .collect();
            sync_monitor_list(&state, &slots);
            let ex_cap = state.settings.lock().unwrap().exclude_from_capture;
            apply_capture_affinity_all(&slots, hud_hwnd, ex_cap, &state);
            ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
        }

        // 3. Process Commands from UI
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                BackendCommand::ToggleFade => {
                    let next = !state.is_enabled.load(Ordering::Relaxed);
                    state.is_enabled.store(next, Ordering::Relaxed);
                    enabled_by_idle = false;
                    let cfg = state.settings.lock().unwrap().clone();
                    let target = if next { cfg.effective_target_opacity() } else { 0.0 };
                    animator.begin_toggle_fade(target, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms);
                    update_tray_tip(msg_hwnd, &mut nid, tray_icon, next, cfg.effective_target_opacity());
                    ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
                    state.request_ui_repaint();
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
                    update_tray_tip(msg_hwnd, &mut nid, tray_icon, true, cfg.effective_target_opacity());
                    ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
                    state.request_ui_repaint();
                }
                BackendCommand::DisableFade => {
                    state.is_enabled.store(false, Ordering::Relaxed);
                    enabled_by_idle = false;
                    let cfg = state.settings.lock().unwrap().clone();
                    animator.begin_toggle_fade(0.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms);
                    update_tray_tip(msg_hwnd, &mut nid, tray_icon, false, cfg.effective_target_opacity());
                    ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
                    state.request_ui_repaint();
                }
                BackendCommand::ActivatePrivacyBlackout => {
                    let cfg = {
                        let mut g = state.settings.lock().unwrap();
                        g.mode = MaskMode::PrivacyLock;
                        g.clone()
                    };
                    state.is_enabled.store(true, Ordering::Relaxed);
                    animator.begin_toggle_fade(1.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms.min(320));
                    update_tray_tip(msg_hwnd, &mut nid, tray_icon, true, 1.0);
                    ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
                    state.request_ui_repaint();
                }
                BackendCommand::SyncSettings { rebind_hotkeys } => {
                    let cfg = state.settings.lock().unwrap().clone();
                    apply_capture_affinity_all(&slots, hud_hwnd, cfg.exclude_from_capture, &state);
                    if rebind_hotkeys {
                        register_all_hotkeys(msg_hwnd, &state, &cfg);
                    }
                    let enabled = state.is_enabled.load(Ordering::Relaxed);
                    if enabled {
                        animator.set_concentration_target(
                            cfg.effective_target_opacity(),
                            cfg.tint.rgb_f32(),
                            cfg.spotlight_radius as f32,
                            cfg.concentration_fade_ms,
                        );
                        ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
                    }
                    update_tray_tip(msg_hwnd, &mut nid, tray_icon, enabled, cfg.effective_target_opacity());
                    state.request_ui_repaint();
                }
                BackendCommand::PreviewEscHud => {
                    let will_exit = state.settings.lock().unwrap().esc_action == crate::config::EscHoldAction::ExitApplication;
                    hud_ctrl.start_preview_demo(will_exit);
                    ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
                }
                BackendCommand::Shutdown => {
                    PostQuitMessage(0);
                }
            }
        }

        // 4. Watchdog: Dual-Engine ESC Emergency Exit State Machine + Idle Auto-Dim
        let is_watchdog_tick = msg.message == WM_TIMER && msg.wParam == TIMER_WATCHDOG_ID;
        let is_anim_tick = anim_timer_active && msg.message == WM_TIMER && msg.wParam == TIMER_ANIM_ID;

        if is_watchdog_tick || is_anim_tick {
            let recording = state.is_recording_shortcut.load(Ordering::Relaxed);
            let async_esc = (GetAsyncKeyState(VK_ESCAPE) as u16 & 0x8000) != 0;
            if !async_esc {
                HOOK_ESC_DOWN.store(false, Ordering::Relaxed);
            }
            let esc_down = async_esc || HOOK_ESC_DOWN.load(Ordering::Relaxed);
            let cfg_snap = state.settings.lock().unwrap().clone();
            let mask_active = state.is_enabled.load(Ordering::Relaxed) || animator.current_opacity > 0.01;

            let (esc_out, hud_frame) = hud_ctrl.tick(
                esc_down,
                recording,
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
                update_tray_tip(msg_hwnd, &mut nid, tray_icon, false, cfg_snap.effective_target_opacity());
                ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
                state.request_ui_repaint();
            }

            if let Some(frame) = hud_frame {
                if let (Some(dib), Some(pri)) = (hud_dib.as_mut(), primary_monitor(&slots)) {
                    present_hud_frame(hud_hwnd, dib, pri, &frame);
                    hud_visible_now = true;
                }
                ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
            } else if hud_visible_now {
                ShowWindow(hud_hwnd, SW_HIDE);
                hud_visible_now = false;
            }

            if esc_out.needs_fast_tick {
                ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
                if state.main_window_visible.load(Ordering::Relaxed) {
                    state.request_ui_repaint();
                }
            }

            if esc_out.trigger_shutdown_app {
                for s in &mut slots {
                    s.hide_all();
                }
                ShowWindow(hud_hwnd, SW_HIDE);
                state.exit_requested.store(true, Ordering::Relaxed);
                state.request_ui_repaint();
                PostQuitMessage(0);
            }

            // Idle auto-dim check (only on 45ms watchdog tick)
            if is_watchdog_tick && cfg_snap.idle_auto_enable_minutes > 0 {
                let idle_sec = system_idle_seconds();
                let enabled = state.is_enabled.load(Ordering::Relaxed);
                if !enabled && idle_sec >= (cfg_snap.idle_auto_enable_minutes * 60) {
                    enabled_by_idle = true;
                    state.is_enabled.store(true, Ordering::Relaxed);
                    animator.begin_toggle_fade(
                        cfg_snap.effective_target_opacity(),
                        cfg_snap.tint.rgb_f32(),
                        cfg_snap.spotlight_radius as f32,
                        850,
                    );
                    ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
                    state.request_ui_repaint();
                } else if enabled && enabled_by_idle && cfg_snap.wake_from_idle_on_input && idle_sec < 1 {
                    enabled_by_idle = false;
                    state.is_enabled.store(false, Ordering::Relaxed);
                    animator.begin_toggle_fade(0.0, cfg_snap.tint.rgb_f32(), cfg_snap.spotlight_radius as f32, 280);
                    ensure_anim_timer(msg_hwnd, &mut anim_timer_active, true);
                    state.request_ui_repaint();
                }
            }

            // 5. High-Refresh Overlay Render Tick (parks to 0Hz when both overlay & HUD settle!)
            if anim_timer_active {
                let still_moving = animator.step();
                let op = animator.current_opacity;
                state.set_live_opacity(op);
                state.set_live_rgb(animator.current_rgb);

                let dragging = state.is_dragging_slider.load(Ordering::Relaxed);
                apply_frame_to_slots(
                    &mut slots,
                    op,
                    animator.current_rgb,
                    animator.current_radius,
                    &cfg_snap,
                    state.is_enabled.load(Ordering::Relaxed),
                    dragging,
                    &mut spotlight_lut,
                );

                let keep_ctrl_top = cfg_snap.exempt_control_window || (dragging && op > 0.88);
                maintain_control_z_order(keep_ctrl_top);

                if state.main_window_visible.load(Ordering::Relaxed) {
                    state.request_ui_repaint();
                }

                let need_continuous_spotlight = state.is_enabled.load(Ordering::Relaxed)
                    && cfg_snap.mode == MaskMode::Spotlight
                    && op > 0.002;
                if !still_moving && !need_continuous_spotlight && !esc_out.needs_fast_tick && !hud_visible_now {
                    ensure_anim_timer(msg_hwnd, &mut anim_timer_active, false);
                }
            }
        }
    }

    // Clean teardown: zero ghost tray icons or leaked hooks
    Shell_NotifyIconW(NIM_DELETE, &nid);
    if tray_icon != 0 {
        DestroyIcon(tray_icon);
    }
    if kb_hook != 0 {
        UnhookWindowsHookEx(kb_hook);
    }
    for i in 1..=4 {
        UnregisterHotKey(msg_hwnd, i);
    }
    for mut s in slots {
        s.destroy();
    }
    if hud_hwnd != 0 {
        DestroyWindow(hud_hwnd);
    }
    if msg_hwnd != 0 {
        DestroyWindow(msg_hwnd);
    }
}

unsafe fn ensure_anim_timer(hwnd: HWND, active: &mut bool, want: bool) {
    if want && !*active {
        SetTimer(hwnd, TIMER_ANIM_ID, 8, 0); // ~120Hz smooth VSync cadence while active
        *active = true;
    } else if !want && *active {
        KillTimer(hwnd, TIMER_ANIM_ID);
        *active = false;
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn apply_frame_to_slots(
    slots: &mut [NativeMonitorSlot],
    opacity: f32,
    rgb: [f32; 3],
    radius_dip: f32,
    cfg: &AppSettings,
    is_enabled: bool,
    dragging_slider: bool,
    lut: &mut [u32; 1024],
) {
    if opacity <= 0.0015 {
        for s in slots {
            s.hide_all();
        }
        return;
    }

    let total = slots.len();
    let is_spotlight = cfg.mode == MaskMode::Spotlight;
    let block_input = is_enabled && cfg.mode == MaskMode::PrivacyLock && cfg.block_input_in_privacy_lock && !dragging_slider;

    let mut cursor = POINT::default();
    if is_spotlight {
        GetCursorPos(&mut cursor);
    }
    let outer_px = if is_spotlight {
        build_spotlight_lut(opacity, rgb, lut)
    } else {
        0
    };

    let alpha_u8 = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    let cr_r = rgb[0].round().clamp(0.0, 255.0) as u32;
    let cr_g = rgb[1].round().clamp(0.0, 255.0) as u32;
    let cr_b = rgb[2].round().clamp(0.0, 255.0) as u32;
    let colorref = cr_r | (cr_g << 8) | (cr_b << 16);

    for slot in slots {
        let cover = if total <= 1 {
            true
        } else {
            match cfg.monitor_target {
                MonitorScope::AllMonitors => true,
                MonitorScope::PrimaryOnly => slot.desc.is_primary,
                MonitorScope::SecondaryOnly => !slot.desc.is_primary,
            }
        };
        if !cover {
            slot.hide_all();
            continue;
        }

        if is_spotlight {
            if slot.visible_mode == 1 {
                ShowWindow(slot.uniform_hwnd, SW_HIDE);
            }
            if slot.spotlight_dib.is_none() {
                slot.spotlight_dib = DibSurface::new(slot.desc.width, slot.desc.height);
            }
            if let Some(dib) = slot.spotlight_dib.as_mut() {
                let rad_px = ((radius_dip * slot.desc.scale_percent as f32) / 100.0).round() as i32;
                let local_cx = cursor.x - slot.desc.x;
                let local_cy = cursor.y - slot.desc.y;
                render_spotlight_buffer(
                    dib.slice_mut(),
                    slot.desc.width,
                    slot.desc.height,
                    local_cx,
                    local_cy,
                    rad_px,
                    lut,
                    outer_px,
                );

                let dst_pt = POINT { x: slot.desc.x, y: slot.desc.y };
                let sz = SIZE { cx: slot.desc.width, cy: slot.desc.height };
                let src_pt = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA,
                };
                let screen_dc = GetDC(0);
                UpdateLayeredWindow(slot.spotlight_hwnd, screen_dc, &dst_pt, &sz, dib.hdc, &src_pt, 0, &blend, ULW_ALPHA);
                ReleaseDC(0, screen_dc);

                if slot.visible_mode != 2 {
                    SetWindowPos(
                        slot.spotlight_hwnd,
                        HWND_TOPMOST,
                        slot.desc.x,
                        slot.desc.y,
                        slot.desc.width,
                        slot.desc.height,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    slot.visible_mode = 2;
                }
            }
        } else {
            if slot.visible_mode == 2 {
                ShowWindow(slot.spotlight_hwnd, SW_HIDE);
            }
            if slot.last_colorref != colorref {
                slot.last_colorref = colorref;
                let mut ud = GetWindowLongPtrW(slot.uniform_hwnd, -21);
                ud = (ud & !0x00FF_FFFF) | (colorref as isize);
                SetWindowLongPtrW(slot.uniform_hwnd, -21, ud);
                InvalidateRect(slot.uniform_hwnd, null(), 1);
            }
            if slot.last_alpha != alpha_u8 {
                slot.last_alpha = alpha_u8;
                SetLayeredWindowAttributes(slot.uniform_hwnd, 0, alpha_u8, LWA_ALPHA);
            }
            slot.set_input_block(block_input);
            if slot.visible_mode != 1 {
                SetWindowPos(
                    slot.uniform_hwnd,
                    HWND_TOPMOST,
                    slot.desc.x,
                    slot.desc.y,
                    slot.desc.width,
                    slot.desc.height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                slot.visible_mode = 1;
            }
        }
    }
}

unsafe fn handle_hotkey_id(
    id: i32,
    state: &Arc<SharedEngineState>,
    animator: &mut SmoothMaskAnimator,
    hud_ctrl: &mut HudAndEmergencyController,
) {
    let mut cfg = state.settings.lock().unwrap().clone();
    let capture_sub = if cfg.exclude_from_capture {
        "对远程软件与截图工具已自动透明隐身"
    } else {
        "当前遮罩同步覆盖录屏与屏幕共享"
    };

    match id {
        1 => {
            let next = !state.is_enabled.load(Ordering::Relaxed);
            state.is_enabled.store(next, Ordering::Relaxed);
            let target = if next { cfg.effective_target_opacity() } else { 0.0 };
            animator.begin_toggle_fade(target, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms);
            if cfg.show_shortcut_osd {
                if next {
                    hud_ctrl.show_brief_osd(
                        "全局屏幕遮罩已启用",
                        format!("{} · 长按 ESC {}秒退出", capture_sub, cfg.esc_hold_seconds),
                        Some(cfg.effective_target_opacity() * 100.0),
                    );
                } else {
                    hud_ctrl.show_brief_osd("全局屏幕遮罩已关闭", "物理显示屏亮度已恢复正常", None);
                }
            }
        }
        2 => {
            if cfg.mode != MaskMode::PrivacyLock {
                cfg.target_opacity = (cfg.target_opacity + 0.10).clamp(0.05, 1.0);
                *state.settings.lock().unwrap() = cfg.clone();
                let mut saved = cfg.clone();
                saved.save();
            }
            if !state.is_enabled.load(Ordering::Relaxed) {
                state.is_enabled.store(true, Ordering::Relaxed);
                animator.begin_toggle_fade(
                    cfg.effective_target_opacity(),
                    cfg.tint.rgb_f32(),
                    cfg.spotlight_radius as f32,
                    cfg.concentration_fade_ms.max(160),
                );
            } else {
                animator.set_concentration_target(
                    cfg.effective_target_opacity(),
                    cfg.tint.rgb_f32(),
                    cfg.spotlight_radius as f32,
                    cfg.concentration_fade_ms.max(160),
                );
            }
            if cfg.show_shortcut_osd {
                hud_ctrl.show_brief_osd("遮罩浓度平滑提升", capture_sub, Some(cfg.effective_target_opacity() * 100.0));
            }
        }
        3 => {
            if cfg.mode == MaskMode::PrivacyLock {
                cfg.mode = MaskMode::Uniform;
                cfg.target_opacity = 0.90;
            } else {
                cfg.target_opacity = (cfg.target_opacity - 0.10).clamp(0.05, 1.0);
            }
            *state.settings.lock().unwrap() = cfg.clone();
            let mut saved = cfg.clone();
            saved.save();

            if state.is_enabled.load(Ordering::Relaxed) {
                animator.set_concentration_target(
                    cfg.effective_target_opacity(),
                    cfg.tint.rgb_f32(),
                    cfg.spotlight_radius as f32,
                    cfg.concentration_fade_ms.max(160),
                );
            }
            if cfg.show_shortcut_osd {
                hud_ctrl.show_brief_osd("遮罩浓度平滑降低", capture_sub, Some(cfg.effective_target_opacity() * 100.0));
            }
        }
        4 => {
            let currently_locked = state.is_enabled.load(Ordering::Relaxed) && cfg.mode == MaskMode::PrivacyLock;
            if currently_locked {
                state.is_enabled.store(false, Ordering::Relaxed);
                animator.begin_toggle_fade(0.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms);
                if cfg.show_shortcut_osd {
                    hud_ctrl.show_brief_osd("已解除 100% 隐私息屏锁", "物理显示屏与鼠标指针已恢复", None);
                }
            } else {
                cfg.mode = MaskMode::PrivacyLock;
                *state.settings.lock().unwrap() = cfg.clone();
                state.is_enabled.store(true, Ordering::Relaxed);
                if !cfg.exempt_control_window {
                    hide_control_window(&state);
                }
                animator.begin_toggle_fade(1.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms.min(300));
                if cfg.show_shortcut_osd {
                    hud_ctrl.show_brief_osd(
                        "100% 隐私息屏锁已激活",
                        format!("{} · 长按 ESC {}秒退出", capture_sub, cfg.esc_hold_seconds),
                        Some(100.0),
                    );
                }
            }
        }
        _ => {}
    }
    state.request_ui_repaint();
}

unsafe fn handle_tray_context_menu(hwnd: HWND, state: &Arc<SharedEngineState>, animator: &mut SmoothMaskAnimator) {
    let menu = CreatePopupMenu();
    if menu == 0 {
        return;
    }
    let enabled = state.is_enabled.load(Ordering::Relaxed);
    let pct = (state.settings.lock().unwrap().effective_target_opacity() * 100.0).round() as u32;
    let toggle_lbl = if enabled {
        format!("渐变关闭全局遮罩 (当前 {}%)", pct)
    } else {
        format!("渐变启用全局遮罩 (目标 {}%)", pct)
    };

    AppendMenuW(menu, MF_STRING, 101, to_wide(&toggle_lbl).as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, 102, to_wide("预设：夜间暖调护眼 (40%)").as_ptr());
    AppendMenuW(menu, MF_STRING, 103, to_wide("预设：OLED 纯黑省电 (72%)").as_ptr());
    AppendMenuW(menu, MF_STRING, 104, to_wide("预设：防窥聚光灯视窗 (88%)").as_ptr());
    AppendMenuW(menu, MF_STRING, 105, to_wide("立即 100% 极暗隐私息屏锁").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, 106, to_wide("打开 WinShade 主控制面板").as_ptr());
    AppendMenuW(menu, MF_STRING, 107, to_wide("安全清除遮罩并退出").as_ptr());

    let mut pt = POINT::default();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_NONOTIFY | TPM_RETURNCMD,
        pt.x,
        pt.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(menu);

    match cmd {
        101 => {
            let next = !enabled;
            state.is_enabled.store(next, Ordering::Relaxed);
            let cfg = state.settings.lock().unwrap().clone();
            animator.begin_toggle_fade(
                if next { cfg.effective_target_opacity() } else { 0.0 },
                cfg.tint.rgb_f32(),
                cfg.spotlight_radius as f32,
                cfg.fade_duration_ms,
            );
        }
        102 => apply_tray_preset(state, animator, MaskMode::Uniform, TintPreset::WarmAmber, 0.40),
        103 => apply_tray_preset(state, animator, MaskMode::Uniform, TintPreset::PureBlack, 0.72),
        104 => apply_tray_preset(state, animator, MaskMode::Spotlight, TintPreset::PureBlack, 0.88),
        105 => {
            let mut g = state.settings.lock().unwrap();
            g.mode = MaskMode::PrivacyLock;
            let cfg = g.clone();
            drop(g);
            if !cfg.exempt_control_window {
                hide_control_window(state);
            }
            state.is_enabled.store(true, Ordering::Relaxed);
            animator.begin_toggle_fade(1.0, cfg.tint.rgb_f32(), cfg.spotlight_radius as f32, cfg.fade_duration_ms.min(300));
        }
        106 => restore_control_window(state),
        107 => {
            state.exit_requested.store(true, Ordering::Relaxed);
            state.request_ui_repaint();
            PostQuitMessage(0);
        }
        _ => {}
    }
    state.request_ui_repaint();
}

fn apply_tray_preset(
    state: &Arc<SharedEngineState>,
    animator: &mut SmoothMaskAnimator,
    mode: MaskMode,
    tint: TintPreset,
    op: f32,
) {
    let mut cfg = state.settings.lock().unwrap();
    cfg.mode = mode;
    cfg.tint = tint;
    cfg.target_opacity = op;
    let snapshot = cfg.clone();
    cfg.save();
    drop(cfg);

    if !state.is_enabled.load(Ordering::Relaxed) {
        state.is_enabled.store(true, Ordering::Relaxed);
        animator.begin_toggle_fade(op, tint.rgb_f32(), snapshot.spotlight_radius as f32, snapshot.fade_duration_ms);
    } else {
        animator.set_concentration_target(op, tint.rgb_f32(), snapshot.spotlight_radius as f32, snapshot.concentration_fade_ms);
    }
}

fn primary_monitor(slots: &[NativeMonitorSlot]) -> Option<&MonitorDesc> {
    slots
        .iter()
        .find(|s| s.desc.is_primary)
        .or_else(|| slots.first())
        .map(|s| &s.desc)
}

fn sync_monitor_list(state: &Arc<SharedEngineState>, slots: &[NativeMonitorSlot]) {
    if let Ok(mut guard) = state.monitors.lock() {
        *guard = slots.iter().map(|s| s.desc.clone()).collect();
    }
}

unsafe fn register_all_hotkeys(hwnd: HWND, state: &Arc<SharedEngineState>, cfg: &AppSettings) {
    for id in 1..=4 {
        UnregisterHotKey(hwnd, id);
    }
    let r1 = register_one_hk(hwnd, HotkeyAction::ToggleOverlay as i32, &cfg.toggle_hotkey);
    let r2 = register_one_hk(hwnd, HotkeyAction::IncreaseOpacity as i32, &cfg.increase_opacity_hotkey);
    let r3 = register_one_hk(hwnd, HotkeyAction::DecreaseOpacity as i32, &cfg.decrease_opacity_hotkey);
    let r4 = register_one_hk(hwnd, HotkeyAction::PrivacyBlackout as i32, &cfg.privacy_blackout_hotkey);
    if let Ok(mut arr) = state.hotkey_status.lock() {
        *arr = [r1, r2, r3, r4];
    }
}

unsafe fn register_one_hk(hwnd: HWND, id: i32, binding: &HotkeyBinding) -> bool {
    if !binding.is_configured() {
        return true;
    }
    let Some(vk) = binding.to_win32_vk() else {
        return false;
    };
    let mut mods = MOD_NOREPEAT;
    if binding.alt { mods |= MOD_ALT; }
    if binding.ctrl { mods |= MOD_CONTROL; }
    if binding.shift { mods |= MOD_SHIFT; }
    if binding.meta { mods |= MOD_WIN; }
    RegisterHotKey(hwnd, id, mods, vk) != 0
}

fn build_nid(hwnd: HWND, icon: HICON, tip: &str) -> NOTIFYICONDATAW {
    let mut sz_tip = [0u16; 128];
    for (i, ch) in tip.encode_utf16().take(126).enumerate() {
        sz_tip[i] = ch;
    }
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: icon,
        szTip: sz_tip,
    }
}

unsafe fn update_tray_tip(hwnd: HWND, nid: &mut NOTIFYICONDATAW, icon: HICON, enabled: bool, op: f32) {
    let tip = if enabled {
        format!("WinShade 幕隐 (Rust) · 运行中 {:.0}%", op * 100.0)
    } else {
        "WinShade 幕隐 (Rust) · 待命就绪".to_string()
    };
    *nid = build_nid(hwnd, icon, &tip);
    Shell_NotifyIconW(NIM_MODIFY, nid);
}

unsafe fn system_idle_seconds() -> u32 {
    let mut lii = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if GetLastInputInfo(&mut lii) != 0 {
        let elapsed_ms = GetTickCount().wrapping_sub(lii.dwTime);
        return elapsed_ms / 1000;
    }
    0
}

unsafe extern "system" fn find_ctrl_wnd_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == lparam as u32 {
        let mut buf = [0u16; 128];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), 127);
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if title.contains("WinShade") && title != "WinShadeMsg" {
                CONTROL_HWND.store(hwnd, Ordering::Relaxed);
                return 0;
            }
        }
    }
    1
}

unsafe fn resolve_control_hwnd() -> HWND {
    let cached = CONTROL_HWND.load(Ordering::Relaxed);
    if cached != 0 {
        return cached;
    }
    let pid = GetCurrentProcessId();
    EnumWindows(find_ctrl_wnd_cb, pid as LPARAM);
    CONTROL_HWND.load(Ordering::Relaxed)
}

unsafe fn restore_control_window(state: &Arc<SharedEngineState>) {
    state.main_window_visible.store(true, Ordering::Relaxed);
    state.show_main_requested.store(true, Ordering::Relaxed);
    let hwnd = resolve_control_hwnd();
    if hwnd != 0 {
        ShowWindow(hwnd, SW_SHOW);
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
    state.request_ui_repaint();
}

unsafe fn hide_control_window(state: &Arc<SharedEngineState>) {
    state.main_window_visible.store(false, Ordering::Relaxed);
    let hwnd = resolve_control_hwnd();
    if hwnd != 0 {
        ShowWindow(hwnd, SW_HIDE);
    }
    state.request_ui_repaint();
}

unsafe fn maintain_control_z_order(keep_topmost: bool) {
    let hwnd = resolve_control_hwnd();
    if hwnd != 0 {
        let insert = if keep_topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        SetWindowPos(hwnd, insert, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

pub fn apply_control_window_effects(dark_mode: bool, exempt_topmost: bool, visible: bool) {
    unsafe {
        let hwnd = resolve_control_hwnd();
        if hwnd == 0 {
            return;
        }
        if !visible {
            ShowWindow(hwnd, SW_HIDE);
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), -1, -1);
            return;
        }
        let dark: i32 = if dark_mode { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        let mica = DWMSBT_MAINWINDOW;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &mica as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        maintain_control_z_order(exempt_topmost);
    }
}

pub fn is_windows_dark_mode() -> bool {
    unsafe {
        let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let val_name = to_wide("AppsUseLightTheme");
        let mut hkey: HKEY = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) == 0 {
            let mut data: u32 = 0;
            let mut cb: u32 = 4;
            let mut ty: u32 = 0;
            let rc = RegQueryValueExW(
                hkey,
                val_name.as_ptr(),
                null(),
                &mut ty,
                &mut data as *mut _ as *mut u8,
                &mut cb,
            );
            RegCloseKey(hkey);
            if rc == 0 {
                return data == 0;
            }
        }
    }
    true
}

pub fn is_autostart_enabled() -> bool {
    unsafe {
        let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let val_name = to_wide("WinShadeRust");
        let mut hkey: HKEY = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) == 0 {
            let mut cb: u32 = 0;
            let rc = RegQueryValueExW(hkey, val_name.as_ptr(), null(), null_mut(), null_mut(), &mut cb);
            RegCloseKey(hkey);
            return rc == 0 && cb > 2;
        }
    }
    false
}

pub fn set_autostart_enabled(enable: bool) -> bool {
    unsafe {
        let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let val_name = to_wide("WinShadeRust");
        let mut hkey: HKEY = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey) == 0 {
            let ok = if enable {
                if let Ok(exe) = std::env::current_exe() {
                    let cmd = format!("\"{}\" --minimized", exe.display());
                    let wide = to_wide(&cmd);
                    RegSetValueExW(
                        hkey,
                        val_name.as_ptr(),
                        0,
                        REG_SZ,
                        wide.as_ptr() as *const u8,
                        (wide.len() * 2) as u32,
                    ) == 0
                } else {
                    false
                }
            } else {
                RegDeleteValueW(hkey, val_name.as_ptr()) == 0
            };
            RegCloseKey(hkey);
            return ok;
        }
    }
    false
}

pub fn environment_summary() -> String {
    "Windows 11 DWM 原生图层合成 · Rust 零拷贝 LUT 聚光引擎".to_string()
}
