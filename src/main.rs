#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod clipboard;
mod emoji;
mod icons;
mod ipc;
mod lookups;
mod math;
mod scanner;
mod settings;
#[cfg(target_os = "linux")]
mod tray;

use eframe::egui;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(unix)]
pub(crate) const SOCKET_PATH: &str = "/tmp/kestrel-spotlight.sock";
#[cfg(windows)]
pub(crate) const SOCKET_PATH: &str = "kestrel-main";

#[cfg(unix)]
pub(crate) const SPOTLIGHT_SOCKET_PATH: &str = "/tmp/kestrel-spotlight-window.sock";
#[cfg(windows)]
pub(crate) const SPOTLIGHT_SOCKET_PATH: &str = "kestrel-spotlight-window";

#[cfg(unix)]
const SPOTLIGHT_LOCK_PATH: &str = "/tmp/kestrel-spotlight.lock";
#[cfg(windows)]
const SPOTLIGHT_LOCK_PATH: &str = "kestrel-spotlight-lock";

fn log_path() -> std::path::PathBuf {
    std::env::temp_dir().join("kestrel.log")
}

pub fn log_msg(msg: &str) {
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path()) {
        let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "[{}] {}", ts, msg);
    }
}

/// Launch another copy of Kestrel (used for the standalone Spotlight and for
/// jumping to Clipboard/Settings) without blocking the current process.
pub fn spawn_kestrel_process(args: &[&str]) {
    let exe = settings::exe_path_string();
    let mut cmd = Command::new(&exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match cmd.spawn() {
        Ok(mut child) => {
            log_msg(&format!("Spawned '{} {:?}'", exe, args));
            // Reap the child so it never becomes a zombie while this process lives.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => log_msg(&format!("Failed to spawn '{} {:?}': {}", exe, args, e)),
    }
}

pub fn spawn_spotlight_process(actions: bool) {
    if actions {
        spawn_kestrel_process(&["--actions"]);
    } else {
        spawn_kestrel_process(&["--spotlight"]);
    }
}

/// Ask the already-running Spotlight to focus itself.
pub fn focus_spotlight_window() -> bool {
    send_ipc_to(SPOTLIGHT_SOCKET_PATH, "show")
}

/// Toggle the Spotlight closed if it is running. Returns false when no
/// Spotlight process is listening.
pub fn toggle_spotlight_window() -> bool {
    send_ipc_to(SPOTLIGHT_SOCKET_PATH, "toggle")
}

/// Show the Spotlight, spawning it when it is not running yet.
pub fn show_spotlight_window(actions: bool) {
    if !focus_spotlight_window() {
        spawn_spotlight_process(actions);
    }
}

/// Toggle the Spotlight closed if it is running.
pub fn close_spotlight_window() {
    let _ = send_ipc_to(SPOTLIGHT_SOCKET_PATH, "close");
}

fn send_ipc_to(path: &str, cmd: &str) -> bool {
    if let Ok(mut stream) = ipc::connect(path) {
        if stream.write_all(cmd.as_bytes()).is_ok() {
            return true;
        }
    }
    false
}

fn send_ipc_command(cmd: &str) -> bool {
    send_ipc_to(SOCKET_PATH, cmd)
}

fn spawn_ipc_listener(
    path: &'static str,
    tx: mpsc::Sender<String>,
    ctx_holder: Arc<Mutex<Option<egui::Context>>>,
) {
    match ipc::bind(path) {
        Ok(listener) => {
            log_msg(&format!("Bound IPC socket {}", path));
            std::thread::spawn(move || loop {
                let Ok(mut stream) = listener.accept() else {
                    break;
                };
                let mut buf = String::new();
                if stream.read_to_string(&mut buf).is_ok() && !buf.trim().is_empty() {
                    let cmd = buf.trim().to_string();
                    log_msg(&format!("IPC received command: {}", cmd));
                    let _ = tx.send(cmd);
                    if let Ok(guard) = ctx_holder.lock() {
                        if let Some(ctx) = guard.as_ref() {
                            ctx.request_repaint();
                        }
                    }
                }
            });
        }
        Err(e) => {
            log_msg(&format!("Failed to bind IPC socket {}: {}", path, e));
        }
    }
}

/// Try to become the one and only Spotlight process. The lock is released
/// automatically when the returned handle is dropped (process exit).
fn acquire_spotlight_lock() -> Option<ipc::SingleInstance> {
    ipc::acquire_single_instance(SPOTLIGHT_LOCK_PATH)
}

/// Tell the X11 window manager that a new application window is starting.
///
/// This is half of the freedesktop startup-notification protocol; winit sends
/// the matching "remove:" message and puts `_NET_STARTUP_ID` on the window. The
/// compositor uses the sequence to treat the window as user-activated, which is
/// what lets the Spotlight keep keyboard focus on GNOME/Wayland.
#[cfg(target_os = "linux")]
pub(crate) fn begin_startup_notification(id: &str, name: &str) {
    use x11_dl::xlib;

    unsafe {
        let xlib = match xlib::Xlib::open() {
            Ok(xlib) => xlib,
            Err(_) => return,
        };
        let display = (xlib.XOpenDisplay)(std::ptr::null());
        if display.is_null() {
            return;
        }
        let root = (xlib.XDefaultRootWindow)(display);
        let begin = (xlib.XInternAtom)(
            display,
            b"_NET_STARTUP_INFO_BEGIN\0".as_ptr() as *const _,
            xlib::False,
        );
        let more = (xlib.XInternAtom)(
            display,
            b"_NET_STARTUP_INFO\0".as_ptr() as *const _,
            xlib::False,
        );
        let carrier = (xlib.XCreateSimpleWindow)(display, root, -100, -100, 1, 1, 0, 0, 0);
        (xlib.XSelectInput)(
            display,
            carrier,
            xlib::StructureNotifyMask | xlib::PropertyChangeMask,
        );

        let message = format!("new: ID=\"{}\" NAME=\"{}\" SCREEN=0", id, name);
        for (index, chunk) in message.as_bytes().chunks(20).enumerate() {
            let mut event: xlib::XEvent = std::mem::zeroed();
            {
                let client = &mut event.client_message;
                client.type_ = xlib::ClientMessage;
                client.send_event = xlib::True;
                client.display = display;
                client.window = carrier;
                client.message_type = if index == 0 { begin } else { more };
                client.format = 8;
                for (offset, byte) in chunk.iter().enumerate() {
                    client.data.set_byte(offset, *byte as std::os::raw::c_char);
                }
            }
            (xlib.XSendEvent)(
                display,
                root,
                xlib::False,
                xlib::PropertyChangeMask,
                &mut event,
            );
        }

        (xlib.XSync)(display, xlib::False);
        (xlib.XDestroyWindow)(display, carrier);
        (xlib.XFlush)(display);
        (xlib.XCloseDisplay)(display);
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn begin_startup_notification(_id: &str, _name: &str) {}

/// Ask the compositor to blur whatever is behind the window.
///
/// KWin (KDE Plasma) honors `_KDE_NET_WM_BLUR_BEHIND_REGION`. An empty region
/// means "blur the whole window". Other compositors simply ignore the property.
#[cfg(target_os = "linux")]
pub fn enable_blur_behind(xid: u64) {
    use x11_dl::xlib;

    unsafe {
        let xlib = match xlib::Xlib::open() {
            Ok(xlib) => xlib,
            Err(_) => return,
        };
        let display = (xlib.XOpenDisplay)(std::ptr::null());
        if display.is_null() {
            return;
        }
        let atom = (xlib.XInternAtom)(
            display,
            b"_KDE_NET_WM_BLUR_BEHIND_REGION\0".as_ptr() as *const _,
            xlib::False,
        );
        if atom != 0 {
            // CARDINAL[] with zero entries blurs the entire window on KWin.
            (xlib.XChangeProperty)(
                display,
                xid,
                atom,
                xlib::XA_CARDINAL,
                32,
                xlib::PropModeReplace,
                std::ptr::null(),
                0,
            );
        }
        (xlib.XFlush)(display);
        (xlib.XCloseDisplay)(display);
    }
}

/// Ask the X11/XWayland window manager to activate one of our own windows.
/// Used for the Spotlight, whose activation request the compositor may ignore.
#[cfg(target_os = "linux")]
pub(crate) fn request_x11_activation(xid: u64) {
    use x11_dl::xlib;

    unsafe {
        let xlib = match xlib::Xlib::open() {
            Ok(xlib) => xlib,
            Err(_) => return,
        };
        let display = (xlib.XOpenDisplay)(std::ptr::null());
        if display.is_null() {
            return;
        }
        let root = (xlib.XDefaultRootWindow)(display);
        let atom = (xlib.XInternAtom)(
            display,
            b"_NET_ACTIVE_WINDOW\0".as_ptr() as *const _,
            xlib::False,
        );
        if atom == 0 {
            (xlib.XCloseDisplay)(display);
            return;
        }

        let mut event: xlib::XEvent = std::mem::zeroed();
        {
            let client = &mut event.client_message;
            client.type_ = xlib::ClientMessage;
            client.send_event = xlib::True;
            client.display = display;
            client.window = xid as xlib::Window;
            client.message_type = atom;
            client.format = 32;
            // 2 = pager/app-initiated activation, timestamp 0 = now.
            client.data.set_long(0, 2);
            client.data.set_long(1, 0);
        }
        (xlib.XSendEvent)(
            display,
            root,
            xlib::False,
            xlib::SubstructureRedirectMask | xlib::SubstructureNotifyMask,
            &mut event,
        );
        // Focus-stealing prevention can still leave the keyboard on the shell
        // while our window is mapped. This is our own window, so setting the
        // X input focus directly is safe and makes typing work immediately.
        (xlib.XSetInputFocus)(
            display,
            xid as xlib::Window,
            xlib::RevertToParent,
            xlib::CurrentTime,
        );
        (xlib.XFlush)(display);
        (xlib.XCloseDisplay)(display);
    }
}

#[cfg(not(target_os = "linux"))]
#[allow(dead_code)]
pub(crate) fn request_x11_activation(_xid: u64) {}

fn parent_pid() -> u32 {
    #[cfg(unix)]
    {
        unsafe { libc::getppid() as u32 }
    }
    #[cfg(windows)]
    {
        0
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    log_msg(&format!(
        "Launching kestrel (pid={}, ppid={}, args={:?}, DISPLAY={:?}, WAYLAND_DISPLAY={:?})",
        std::process::id(),
        parent_pid(),
        args,
        std::env::var("DISPLAY").ok(),
        std::env::var("WAYLAND_DISPLAY").ok()
    ));

    // Run through XWayland when available. winit ignores WINIT_UNIX_BACKEND on
    // 0.30+, so remove the Wayland display to select the X11 backend. X11 lets
    // us center the Spotlight and keep it always-on-top; global keybindings are
    // still registered through the real desktop environment (GNOME/KDE/Hyprland).
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some() && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        std::env::remove_var("WAYLAND_DISPLAY");
        log_msg("Using XWayland (X11) for window positioning");
    }

    let requested_mode = if args.iter().any(|a| a == "--spotlight" || a == "--toggle") {
        "spotlight"
    } else if args.iter().any(|a| a == "--clipboard") {
        "clipboard"
    } else if args.iter().any(|a| a == "--actions") {
        "actions"
    } else if args.iter().any(|a| a == "--tray") {
        "tray"
    } else if args.iter().any(|a| a == "--settings-window") {
        "settings-window"
    } else if args.iter().any(|a| a == "--clipboard-window") {
        "clipboard-window"
    } else {
        // Default when launched from the app menu: Settings & Control window
        "settings"
    };

    // Tray mode is a small IPC/tray host. It does not initialize Egui, winit,
    // a renderer, application catalogs, or a clipboard watcher.
    if requested_mode == "tray" {
        if send_ipc_command("tray") {
            return Ok(());
        }
        let _ = ipc::cleanup(SOCKET_PATH);
        let listener = ipc::bind(SOCKET_PATH).map_err(|e| eframe::Error::AppCreation(Box::new(e)))?;
        #[cfg(target_os = "linux")]
        tray::spawn_light_tray();
        log_msg("Started lightweight tray host (no Egui window)");
        loop {
            let Ok(mut stream) = listener.accept() else {
                break;
            };
            let mut buf = String::new();
            if stream.read_to_string(&mut buf).is_err() {
                continue;
            }
            match buf.trim() {
                "settings" => spawn_kestrel_process(&["--settings-window"]),
                "clipboard" => spawn_kestrel_process(&["--clipboard-window"]),
                "spotlight" => show_spotlight_window(false),
                "actions" => show_spotlight_window(true),
                "tray" => {}
                _ => {}
            }
        }
        ipc::cleanup(SOCKET_PATH);
        return Ok(());
    }

    let spotlight_only = matches!(requested_mode, "spotlight" | "actions");
    let utility_window = matches!(requested_mode, "settings-window" | "clipboard-window");

    // Held for the lifetime of a Spotlight process so two shortcut presses in
    // quick succession can never open two search windows.
    let mut _spotlight_lock: Option<ipc::SingleInstance> = None;

    if spotlight_only {
        // If a Spotlight is already open, ask it to close and exit. This makes
        // the global shortcut behave as a toggle without needing the Settings
        // process to be awake.
        if send_ipc_to(SPOTLIGHT_SOCKET_PATH, "toggle") {
            log_msg("Existing Spotlight toggled closed; exiting");
            return Ok(());
        }
        match acquire_spotlight_lock() {
            Some(lock) => _spotlight_lock = Some(lock),
            None => {
                // Another Spotlight is still starting up. Wait briefly for its
                // IPC socket to appear, then toggle it closed instead of
                // opening a duplicate window.
                for _ in 0..40 {
                    if send_ipc_to(SPOTLIGHT_SOCKET_PATH, "toggle") {
                        log_msg("Toggled a starting Spotlight closed; exiting");
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                log_msg("Another Spotlight holds the lock but has no socket; exiting");
                return Ok(());
            }
        }
    } else if !utility_window && send_ipc_command(requested_mode) {
        // Wake the existing Kestrel instance and exit
        log_msg(&format!(
            "Sent IPC command '{}' to existing Kestrel instance and exiting",
            requested_mode
        ));
        return Ok(());
    }

    let (ipc_tx, ipc_rx) = mpsc::channel::<String>();
    let ctx_holder: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));

    if !spotlight_only && !utility_window {
        // System tray: Linux StatusNotifierItem via ksni. macOS and Windows
        // currently run window-only (the Settings window stays reachable from
        // the app menu / taskbar and the global shortcut).
        #[cfg(target_os = "linux")]
        tray::spawn_tray(ipc_tx.clone(), ctx_holder.clone());
    }

    // The Settings process and the Spotlight process each have their own
    // private socket. The Spotlight's socket is what allows the shortcut to
    // toggle an already-open search bar.
    if !utility_window {
        let socket_path = if spotlight_only {
            SPOTLIGHT_SOCKET_PATH
        } else {
            SOCKET_PATH
        };
        spawn_ipc_listener(socket_path, ipc_tx, ctx_holder.clone());
    }

    let (title, options) = if spotlight_only {
        (
            "Kestrel Search",
            eframe::NativeOptions {
                viewport: egui::ViewportBuilder::default()
                    .with_title("Kestrel Search")
                    .with_inner_size([680.0, 84.0])
                    .with_decorations(false)
                    .with_transparent(true)
                    .with_visible(true)
                    .with_resizable(false)
                    .with_always_on_top(),
                ..Default::default()
            },
        )
    } else {
        let main_visible = matches!(
            requested_mode,
            "settings" | "clipboard" | "settings-window" | "clipboard-window"
        );
        (
            "Kestrel",
            eframe::NativeOptions {
                viewport: egui::ViewportBuilder::default()
                    .with_title("Kestrel")
                    .with_inner_size([720.0, 560.0])
                    .with_decorations(true)
                    .with_transparent(false)
                    .with_visible(main_visible)
                    .with_resizable(true),
                ..Default::default()
            },
        )
    };

    log_msg(&format!("Starting eframe in mode '{}'", requested_mode));

    // Mark this launch as a user-initiated startup so the compositor gives the
    // Spotlight keyboard focus instead of leaving focus in the previous app.
    if spotlight_only {
        let startup_id = format!(
            "kestrel-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_millis()
        );
        begin_startup_notification(&startup_id, "Kestrel Search");
        std::env::set_var("DESKTOP_STARTUP_ID", startup_id);
        log_msg("Sent startup notification token for Spotlight");
    }
    let res = eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::KestrelApp::new(
                cc,
                ipc_rx,
                ctx_holder.clone(),
                requested_mode,
            )))
        }),
    );

    if spotlight_only {
        let _ = ipc::cleanup(SPOTLIGHT_SOCKET_PATH);
    }

    if let Err(ref e) = res {
        log_msg(&format!("eframe exited with error: {}", e));
        eprintln!("Kestrel error: {}", e);
    } else {
        log_msg("eframe exited cleanly");
    }
    res
}
