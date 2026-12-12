use std::sync::atomic::Ordering;
use crate::config::MaskMode;
use crate::platform::{BackendCommand, BackendController};

/// Parses remote CLI control arguments (`--toggle`, `--on`, `--off`, `--blackout`, `--opacity 70`, `--spotlight`, `--show`, `--quit`).
/// Returns `Some(wire_command)` if the user invoked a remote CLI command.
pub fn parse_cli_remote_command(args: &[String]) -> Option<String> {
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--toggle" => return Some("toggle".into()),
            "--on" => return Some("on".into()),
            "--off" => return Some("off".into()),
            "--blackout" => return Some("blackout".into()),
            "--spotlight" => return Some("spotlight".into()),
            "--show" => return Some("show".into()),
            "--quit" => return Some("quit".into()),
            "--opacity" => {
                if let Some(val) = args.get(i + 1) {
                    if let Ok(pct) = val.parse::<u32>() {
                        return Some(format!("opacity:{}", pct.clamp(5, 100)));
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Attempts to deliver a command to an already-running WinShade instance.
/// Returns `true` if an existing instance accepted the command.
pub fn try_send_to_existing(command: &str) -> bool {
    #[cfg(unix)]
    {
        unix_ipc::try_send(command)
    }
    #[cfg(windows)]
    {
        windows_ipc::try_send(command)
    }
}

/// Starts the lightweight background single-instance IPC listener.
pub fn start_ipc_server(controller: BackendController) {
    #[cfg(unix)]
    unix_ipc::spawn_server(controller);
    #[cfg(windows)]
    windows_ipc::spawn_server(controller);
}

fn dispatch_wire_command(controller: &BackendController, raw: &str) {
    let cmd = raw.trim();
    if cmd == "toggle" {
        controller.send(BackendCommand::ToggleFade);
    } else if cmd == "on" {
        controller.send(BackendCommand::EnableFade);
    } else if cmd == "off" {
        controller.send(BackendCommand::DisableFade);
    } else if cmd == "blackout" {
        controller.send(BackendCommand::ActivatePrivacyBlackout);
    } else if cmd == "spotlight" {
        {
            let mut g = controller.state.settings.lock().unwrap();
            g.mode = if g.mode == MaskMode::Spotlight {
                MaskMode::Uniform
            } else {
                MaskMode::Spotlight
            };
            g.save();
        }
        if !controller.state.is_enabled.load(Ordering::Relaxed) {
            controller.send(BackendCommand::EnableFade);
        } else {
            controller.send(BackendCommand::SyncSettings { rebind_hotkeys: false });
        }
    } else if let Some(rest) = cmd.strip_prefix("opacity:") {
        if let Ok(pct) = rest.parse::<u32>() {
            {
                let mut g = controller.state.settings.lock().unwrap();
                g.target_opacity = (pct.clamp(5, 100) as f32) / 100.0;
                if g.mode == MaskMode::PrivacyLock && pct < 100 {
                    g.mode = MaskMode::Uniform;
                }
                g.save();
            }
            if !controller.state.is_enabled.load(Ordering::Relaxed) {
                controller.send(BackendCommand::EnableFade);
            } else {
                controller.send(BackendCommand::SyncSettings { rebind_hotkeys: false });
            }
        }
    } else if cmd == "show" {
        controller.state.main_window_visible.store(true, Ordering::Relaxed);
        controller.state.show_main_requested.store(true, Ordering::Relaxed);
        controller.state.request_ui_repaint();
    } else if cmd == "quit" {
        controller.state.exit_requested.store(true, Ordering::Relaxed);
        controller.send(BackendCommand::Shutdown);
        controller.state.request_ui_repaint();
    }
}

#[cfg(unix)]
mod unix_ipc {
    use super::dispatch_wire_command;
    use crate::platform::BackendController;
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::time::Duration;

    fn socket_path() -> PathBuf {
        if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR") {
            return PathBuf::from(rt).join("winshade-rust.sock");
        }
        let uid = unsafe { libc::geteuid() };
        PathBuf::from(format!("/tmp/winshade-rust-{uid}.sock"))
    }

    pub fn try_send(command: &str) -> bool {
        let path = socket_path();
        if let Ok(mut stream) = UnixStream::connect(&path) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));
            let _ = stream.write_all(command.as_bytes());
            let _ = stream.flush();
            return true;
        }
        false
    }

    pub fn spawn_server(controller: BackendController) {
        let path = socket_path();
        let _ = std::fs::remove_file(&path);
        let Ok(listener) = UnixListener::bind(&path) else {
            return;
        };

        let _ = std::thread::Builder::new()
            .name("winshade-unix-ipc".into())
            .spawn(move || {
                for incoming in listener.incoming() {
                    if let Ok(mut stream) = incoming {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                        let mut buf = [0u8; 128];
                        if let Ok(n) = stream.read(&mut buf) {
                            if n > 0 {
                                let msg = String::from_utf8_lossy(&buf[..n]);
                                dispatch_wire_command(&controller, &msg);
                            }
                        }
                    }
                }
                let _ = std::fs::remove_file(&path);
            });
    }
}

#[cfg(windows)]
mod windows_ipc {
    use super::dispatch_wire_command;
    use crate::platform::BackendController;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    const PIPE_NAME: &str = r"\\.\pipe\WinShadeRustIpc_v2";
    const PIPE_ACCESS_INBOUND: u32 = 0x0000_0001;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateNamedPipeW(
            lpName: *const u16,
            dwOpenMode: u32,
            dwPipeMode: u32,
            nMaxInstances: u32,
            nOutBufferSize: u32,
            nInBufferSize: u32,
            nDefaultTimeOut: u32,
            lpSecurityAttributes: *const c_void,
        ) -> isize;
        fn ConnectNamedPipe(hNamedPipe: isize, lpOverlapped: *mut c_void) -> i32;
        fn DisconnectNamedPipe(hNamedPipe: isize) -> i32;
        fn CreateFileW(
            lpFileName: *const u16,
            dwDesiredAccess: u32,
            dwShareMode: u32,
            lpSecurityAttributes: *const c_void,
            dwCreationDisposition: u32,
            dwFlagsAndAttributes: u32,
            hTemplateFile: isize,
        ) -> isize;
        fn ReadFile(
            hFile: isize,
            lpBuffer: *mut u8,
            nNumberOfBytesToRead: u32,
            lpNumberOfBytesRead: *mut u32,
            lpOverlapped: *mut c_void,
        ) -> i32;
        fn WriteFile(
            hFile: isize,
            lpBuffer: *const u8,
            nNumberOfBytesToWrite: u32,
            lpNumberOfBytesWritten: *mut u32,
            lpOverlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(hObject: isize) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn try_send(command: &str) -> bool {
        unsafe {
            let name = wide(PIPE_NAME);
            let h = CreateFileW(name.as_ptr(), GENERIC_WRITE, 0, null(), OPEN_EXISTING, 0, 0);
            if h == INVALID_HANDLE_VALUE || h == 0 {
                return false;
            }
            let bytes = command.as_bytes();
            let mut written: u32 = 0;
            let ok = WriteFile(h, bytes.as_ptr(), bytes.len() as u32, &mut written, null_mut()) != 0;
            CloseHandle(h);
            ok
        }
    }

    pub fn spawn_server(controller: BackendController) {
        let _ = std::thread::Builder::new()
            .name("winshade-win32-ipc".into())
            .spawn(move || unsafe {
                let name = wide(PIPE_NAME);
                let pipe = CreateNamedPipeW(
                    name.as_ptr(),
                    PIPE_ACCESS_INBOUND,
                    PIPE_TYPE_BYTE | PIPE_WAIT,
                    4,
                    0,
                    256,
                    0,
                    null(),
                );
                if pipe == INVALID_HANDLE_VALUE || pipe == 0 {
                    return;
                }
                loop {
                    let _ = ConnectNamedPipe(pipe, null_mut());
                    let mut buf = [0u8; 128];
                    let mut read_n: u32 = 0;
                    if ReadFile(pipe, buf.as_mut_ptr(), buf.len() as u32, &mut read_n, null_mut()) != 0 && read_n > 0 {
                        let msg = String::from_utf8_lossy(&buf[..read_n as usize]);
                        dispatch_wire_command(&controller, &msg);
                    }
                    DisconnectNamedPipe(pipe);
                }
            });
    }
}
