//! Snow for Windows — снег копится на верхних кромках настоящих окон и на панели задач.
//! Одно прозрачное окно поверх основного монитора, клики насквозь; положения окон страница
//! спрашивает раз в кадр (`scan`). Трей: пауза, сила снегопада, снег поверх окон, очистить, автозапуск.
//! Фоновый поток: полноэкранное приложение (игра, видео) — прячем снег; раз в секунду поднимаем окно наверх.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, Wry,
};

const MAIN: &str = "snow";
const FOLLOW_URL: &str = "https://www.instagram.com/swwezo/";
const LEVELS: [&str; 3] = ["Light", "Normal", "Blizzard"];

#[derive(Serialize, Deserialize, Clone, Copy)]
struct Prefs {
    level: u8,
    over: bool,
    paused: bool,
}
impl Default for Prefs {
    fn default() -> Self {
        Prefs { level: 1, over: true, paused: false }
    }
}

/// То, что уходит странице событием `snow:set`.
#[derive(Serialize, Clone)]
struct SetMsg {
    level: u8,
    over: bool,
    paused: bool,
    full: bool,
    clear: bool,
    toast: bool,
}

struct State {
    prefs: Mutex<Prefs>,
    full: Mutex<bool>,
    menu: Mutex<Option<MenuRefs>>,
}

struct MenuRefs {
    pause: CheckMenuItem<Wry>,
    levels: Vec<CheckMenuItem<Wry>>,
    over: CheckMenuItem<Wry>,
    autostart: CheckMenuItem<Wry>,
}

fn prefs_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("settings.json"))
}

fn load_prefs(app: &AppHandle) -> (Prefs, bool) {
    let Some(p) = prefs_path(app) else { return (Prefs::default(), true) };
    match std::fs::read_to_string(&p) {
        Ok(s) => (serde_json::from_str(&s).unwrap_or_default(), false),
        Err(_) => (Prefs::default(), true),
    }
}

fn save_prefs(app: &AppHandle, p: Prefs) {
    if let Some(path) = prefs_path(app) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, serde_json::to_string(&p).unwrap_or_default());
    }
}

fn send(app: &AppHandle, clear: bool, toast: bool) {
    let st = app.state::<State>();
    let p = *st.prefs.lock().unwrap();
    let full = *st.full.lock().unwrap();
    let _ = app.emit_to(MAIN, "snow:set", SetMsg { level: p.level, over: p.over, paused: p.paused, full, clear, toast });
}

fn sync_menu(app: &AppHandle) {
    let st = app.state::<State>();
    let p = *st.prefs.lock().unwrap();
    let guard = st.menu.lock().unwrap();
    if let Some(m) = guard.as_ref() {
        let _ = m.pause.set_checked(p.paused);
        for (i, it) in m.levels.iter().enumerate() {
            let _ = it.set_checked(i as u8 == p.level);
        }
        let _ = m.over.set_checked(p.over);
        let _ = m.autostart.set_checked(platform::autostart_get());
    }
}

fn update(app: &AppHandle, f: impl FnOnce(&mut Prefs)) {
    let st = app.state::<State>();
    let p = {
        let mut g = st.prefs.lock().unwrap();
        f(&mut *g);
        *g
    };
    save_prefs(app, p);
    sync_menu(app);
    send(app, false, false);
}

// ── команды страницы ────────────────────────────────────────────────────

#[derive(Serialize, Default)]
pub struct R {
    id: String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    max: bool,
}

#[derive(Serialize, Default)]
pub struct Scan {
    ox: i32,
    oy: i32,
    wins: Vec<R>,
    bar: Option<R>,
    cx: i32,
    cy: i32,
    btn: bool,
}

#[tauri::command]
async fn scan(window: tauri::WebviewWindow) -> Scan {
    let own = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    platform::scan(own)
}

/// Страница загрузилась — показать окно (без фокуса), клики насквозь.
#[tauri::command]
fn snow_ready(window: tauri::WebviewWindow) {
    let _ = window.set_ignore_cursor_events(true);
    if let Ok(h) = window.hwnd() {
        platform::prepare_overlay(h.0 as isize);
    }
    let _ = window.set_ignore_cursor_events(true);
    let app = window.app_handle();
    send(app, false, false);
}

/// Замеры из страницы в тестовом режиме (SNOW_LOG=путь).
#[tauri::command]
fn snow_log(line: String) {
    if let Ok(path) = std::env::var("SNOW_LOG") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{line}");
        }
    }
}

fn open_overlay(app: &AppHandle, prefs: Prefs, first: bool) {
    let Some(mon) = app.primary_monitor().ok().flatten() else { return };
    let sf = mon.scale_factor();
    let pos = *mon.position();
    let size = *mon.size();
    let test = std::env::var("SNOW_TEST").is_ok();
    let init = format!(
        "window.__SNOW__ = {{ level: {}, over: {}, paused: {}, first: {}, test: {} }};",
        prefs.level, prefs.over, prefs.paused, first || test, test
    );
    let built = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title("Snow")
        .initialization_script(&init)
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .position(pos.x as f64 / sf, pos.y as f64 / sf)
        .inner_size(size.width as f64 / sf, size.height as f64 / sf)
        .build();
    match built {
        Ok(w) => {
            let _ = w.set_ignore_cursor_events(true);
        }
        Err(e) => eprintln!("snow window: {e}"),
    }
}

/// Полный экран (игра, видео, презентация) — прятать снег; раз в секунду поднимать окно над остальными;
/// сменилось разрешение основного монитора — пересоздать окно.
fn watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut tick: u32 = 0;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(250));
            tick = tick.wrapping_add(1);
            let Some(w) = app.get_webview_window(MAIN) else { continue };
            let Ok(h) = w.hwnd() else { continue };
            let own = h.0 as isize;
            let full = platform::fullscreen(own);
            let changed = {
                let st = app.state::<State>();
                let mut g = st.full.lock().unwrap();
                let c = *g != full;
                *g = full;
                c
            };
            if changed {
                platform::show(own, !full);
                send(&app, false, false);
            }
            if tick % 4 == 0 && !full {
                platform::raise(own);
            }
            if tick % 8 == 0 {
                if let (Some(mon), Ok(sz)) = (app.primary_monitor().ok().flatten(), w.inner_size()) {
                    let ms = mon.size();
                    if ms.width != sz.width || ms.height != sz.height {
                        let _ = w.set_position(*mon.position());
                        let _ = w.set_size(*ms);
                        let _ = w.eval("location.reload()");
                    }
                }
            }
        }
    });
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // exe запустили ещё раз — снять паузу и показать подсказку
            update(app, |p| p.paused = false);
            send(app, false, true);
        }))
        .manage(State { prefs: Mutex::new(Prefs::default()), full: Mutex::new(false), menu: Mutex::new(None) })
        .invoke_handler(tauri::generate_handler![scan, snow_ready, snow_log])
        .setup(|app| {
            let handle = app.handle().clone();
            let (prefs, first) = load_prefs(&handle);
            *app.state::<State>().prefs.lock().unwrap() = prefs;
            if first {
                save_prefs(&handle, prefs);
            }

            let title = MenuItem::with_id(app, "title", "Snow for Windows", false, None::<&str>)?;
            let pause = CheckMenuItem::with_id(app, "pause", "Pause snow", true, prefs.paused, None::<&str>)?;
            let mut levels = Vec::new();
            for (i, name) in LEVELS.iter().enumerate() {
                levels.push(CheckMenuItem::with_id(app, format!("level:{i}"), *name, true, i as u8 == prefs.level, None::<&str>)?);
            }
            let level_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = levels.iter().map(|l| l as &dyn tauri::menu::IsMenuItem<Wry>).collect();
            let level_menu = Submenu::with_items(app, "Snowfall", true, &level_refs)?;
            let over = CheckMenuItem::with_id(app, "over", "Snowflakes over windows", true, prefs.over, None::<&str>)?;
            let clear = MenuItem::with_id(app, "clear", "Clear all snow", true, None::<&str>)?;
            let autostart = CheckMenuItem::with_id(app, "autostart", "Start with Windows", true, platform::autostart_get(), None::<&str>)?;
            let follow = MenuItem::with_id(app, "follow", "More from swwezo ❄", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let s1 = PredefinedMenuItem::separator(app)?;
            let s2 = PredefinedMenuItem::separator(app)?;
            let s3 = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&title, &s1, &pause, &level_menu, &over, &clear, &s2, &autostart, &follow, &s3, &quit])?;
            *app.state::<State>().menu.lock().unwrap() = Some(MenuRefs { pause, levels, over, autostart });

            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().cloned().expect("app icon"))
                .tooltip("Snow for Windows")
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(|app, ev| {
                    let id = ev.id.as_ref();
                    match id {
                        "pause" => update(app, |p| p.paused = !p.paused),
                        "over" => update(app, |p| p.over = !p.over),
                        "clear" => send(app, true, false),
                        "autostart" => {
                            platform::autostart_set(!platform::autostart_get());
                            sync_menu(app);
                        }
                        "follow" => {
                            let _ = std::process::Command::new("explorer").arg(FOLLOW_URL).spawn();
                        }
                        "quit" => app.exit(0),
                        _ => {
                            if let Some(n) = id.strip_prefix("level:").and_then(|s| s.parse::<u8>().ok()) {
                                update(app, |p| {
                                    p.level = n;
                                    p.paused = false;
                                });
                            }
                        }
                    }
                })
                .build(app)?;

            open_overlay(&handle, prefs, first);
            watcher(handle);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to start Snow for Windows");
}

// ── Windows ───────────────────────────────────────────────────────────────

#[cfg(windows)]
mod platform {
    use super::{Scan, R};
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::Mutex;
    use std::time::Instant;
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows_sys::Win32::System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Неизменное про окно: класс и процесс — спрашиваем один раз.
    #[derive(Clone)]
    struct Info {
        class: String,
        pid: u32,
        cloaked: bool,
        cloaked_at: Instant,
    }
    static CACHE: Mutex<Option<HashMap<isize, Info>>> = Mutex::new(None);

    unsafe extern "system" fn collect(h: HWND, lp: LPARAM) -> BOOL {
        let v = &mut *(lp as *mut Vec<isize>);
        v.push(h as isize);
        1
    }

    fn class_of(h: HWND) -> String {
        let mut buf = [0u16; 128];
        let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    fn frame(h: HWND) -> Option<RECT> {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let hr = unsafe {
            DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS as _, &mut r as *mut RECT as *mut c_void, std::mem::size_of::<RECT>() as u32)
        };
        if hr != 0 && unsafe { GetWindowRect(h, &mut r) } == 0 {
            return None;
        }
        Some(r)
    }

    fn is_cloaked(h: HWND) -> bool {
        let mut c: u32 = 0;
        let hr = unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED as _, &mut c as *mut u32 as *mut c_void, 4) };
        hr == 0 && c != 0
    }

    fn own_rect(own: isize) -> RECT {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetWindowRect(own as HWND, &mut r) };
        r
    }

    /// Окна сверху вниз по глубине, которые держат снег (и закрывают снег окон под ними).
    pub fn scan(own: isize) -> Scan {
        let mut list: Vec<isize> = Vec::with_capacity(256);
        unsafe { EnumWindows(Some(collect), &mut list as *mut Vec<isize> as LPARAM) };
        let me = unsafe { GetCurrentProcessId() };
        let mon = own_rect(own);
        let (mw, mh) = ((mon.right - mon.left).max(1), (mon.bottom - mon.top).max(1));
        let mut out = Scan { ox: mon.left, oy: mon.top, ..Default::default() };

        let mut guard = CACHE.lock().unwrap();
        let cache = guard.get_or_insert_with(HashMap::new);
        if cache.len() > 2000 {
            cache.clear();
        }
        let now = Instant::now();

        for &hi in &list {
            if hi == own {
                continue;
            }
            let h = hi as HWND;
            unsafe {
                if IsWindowVisible(h) == 0 || IsIconic(h) != 0 {
                    continue;
                }
            }
            let info = cache.entry(hi).or_insert_with(|| {
                let mut pid = 0u32;
                unsafe { GetWindowThreadProcessId(h, &mut pid) };
                Info { class: class_of(h), pid, cloaked: is_cloaked(h), cloaked_at: now }
            });
            if now.duration_since(info.cloaked_at).as_millis() > 400 {
                info.cloaked = is_cloaked(h);
                info.cloaked_at = now;
            }
            if info.pid == me || info.cloaked {
                continue;
            }
            let class = info.class.clone();
            if class == "Shell_TrayWnd" {
                if out.bar.is_none() {
                    if let Some(r) = frame(h) {
                        out.bar = Some(R { id: "bar".into(), x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top, max: false });
                    }
                }
                continue;
            }
            if matches!(
                class.as_str(),
                "Progman" | "WorkerW" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "Windows.UI.Core.CoreWindow"
                    | "XamlExplorerHostIslandWindow" | "TopLevelWindowForOverflowXamlIsland" | "ForegroundStaging"
                    | "MultitaskingViewFrame" | "TaskListThumbnailWnd" | "#32768" | "tooltips_class32"
            ) {
                continue;
            }
            let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
            if ex & (WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE) != 0 {
                continue;
            }
            // полупрозрачные и фигурные виджеты снег не держат
            if ex & WS_EX_LAYERED != 0 {
                let (mut key, mut alpha, mut flags) = (0u32, 255u8, 0u32);
                let ok = unsafe { GetLayeredWindowAttributes(h, &mut key, &mut alpha, &mut flags) };
                if ok == 0 || flags & LWA_COLORKEY != 0 || (flags & LWA_ALPHA != 0 && alpha < 77) {
                    continue;
                }
            }
            if unsafe { GetWindowTextLengthW(h) } == 0 {
                continue;
            }
            let Some(r) = frame(h) else { continue };
            let (ww, wh) = (r.right - r.left, r.bottom - r.top);
            if ww < 100 || wh < 50 {
                continue;
            }
            // не пересекается с монитором
            if r.right <= mon.left || r.left >= mon.right || r.bottom <= mon.top || r.top >= mon.bottom {
                continue;
            }
            let max = unsafe { IsZoomed(h) } != 0 || (ww >= mw && wh >= mh * 9 / 10);
            out.wins.push(R { id: format!("{hi:x}"), x: r.left, y: r.top, w: ww, h: wh, max });
            if out.wins.len() >= 40 {
                break;
            }
        }
        drop(guard);

        let mut p = POINT { x: -99999, y: -99999 };
        unsafe { GetCursorPos(&mut p) };
        out.cx = p.x;
        out.cy = p.y;
        let vk = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 { VK_RBUTTON } else { VK_LBUTTON };
        out.btn = (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0;
        out
    }

    /// Игра / видео / презентация на весь экран основного монитора.
    pub fn fullscreen(own: isize) -> bool {
        let mut st = 0;
        let shell_busy = unsafe { SHQueryUserNotificationState(&mut st) } == 0
            && (st == QUNS_RUNNING_D3D_FULL_SCREEN || st == QUNS_PRESENTATION_MODE || st == QUNS_BUSY);
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() || fg as isize == own {
            return st == QUNS_RUNNING_D3D_FULL_SCREEN;
        }
        let class = class_of(fg);
        if class == "Progman" || class == "WorkerW" || class == "Shell_TrayWnd" {
            return false;
        }
        let mon = own_rect(own);
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if unsafe { GetWindowRect(fg, &mut r) } == 0 {
            return false;
        }
        let covers = r.left <= mon.left && r.top <= mon.top && r.right >= mon.right && r.bottom >= mon.bottom;
        let zoomed = unsafe { IsZoomed(fg) } != 0;
        // развёрнутое обычное окно (с заголовком) — не полный экран; без заголовка на весь монитор — полный
        let style = unsafe { GetWindowLongPtrW(fg, GWL_STYLE) } as u32;
        let captioned = style & WS_CAPTION == WS_CAPTION;
        (covers && (!zoomed || !captioned)) || (covers && shell_busy) || st == QUNS_RUNNING_D3D_FULL_SCREEN
    }

    /// Стили оверлея: не в Alt+Tab, не берёт фокус; NonRudeHWND — чтобы Explorer не считал его
    /// полноэкранным приложением (иначе глушит уведомления и путает развёрнутые окна).
    pub fn prepare_overlay(own: isize) {
        let h = own as HWND;
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST) as isize);
            let name = w("NonRudeHWND");
            SetPropW(h, name.as_ptr(), 1usize as *mut c_void);
            ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        raise(own);
    }

    pub fn show(own: isize, on: bool) {
        unsafe { ShowWindow(own as HWND, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        if on {
            raise(own);
        }
    }

    pub fn raise(own: isize) {
        unsafe {
            SetWindowPos(own as HWND, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
    }

    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const NAME: &str = "SnowForWindows";

    pub fn autostart_get() -> bool {
        let (k, n) = (w(RUN), w(NAME));
        let mut size: u32 = 0;
        let r = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut size)
        };
        r == 0
    }

    pub fn autostart_set(on: bool) {
        let (k, n) = (w(RUN), w(NAME));
        unsafe {
            if on {
                let Ok(exe) = std::env::current_exe() else { return };
                let v = w(&format!("\"{}\"", exe.display()));
                RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), REG_SZ, v.as_ptr() as *const c_void, (v.len() * 2) as u32);
            } else {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr());
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::Scan;
    pub fn scan(_own: isize) -> Scan {
        Scan::default()
    }
    pub fn fullscreen(_own: isize) -> bool {
        false
    }
    pub fn prepare_overlay(_own: isize) {}
    pub fn show(_own: isize, _on: bool) {}
    pub fn raise(_own: isize) {}
    pub fn autostart_get() -> bool {
        false
    }
    pub fn autostart_set(_on: bool) {}
}
