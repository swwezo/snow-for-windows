//! Snow for Windows — снег копится на верхних кромках настоящих окон и на панели задач.
//! На каждый монитор — своё прозрачное окно поверх всего, клики насквозь; положения окон страница
//! спрашивает раз в кадр (`scan`). Трей: пауза, сила снегопада, снег поверх окон, очистить, автозапуск.
//! Фоновый поток: полноэкранное приложение (игра, видео) или экран блокировки — прячем снег; раз в секунду
//! поднимаем окна наверх; сменились мониторы (подключили, сменили разрешение или масштаб) — пересоздаём окна.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, Wry,
};

const FOLLOW_URL: &str = "https://www.instagram.com/swwezo/";
const UPDATES_URL: &str = "https://github.com/swwezo/snow-for-windows/releases/latest";
const WEBVIEW2_URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
const LEVELS: [&str; 3] = ["Light", "Normal", "Blizzard"];
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(default)]
struct Prefs {
    level: u8,
    over: bool,
    paused: bool,
    /// не показывать снег на скриншотах и в записи экрана / стримах
    hide_capture: bool,
}
impl Default for Prefs {
    fn default() -> Self {
        Prefs { level: 1, over: true, paused: false, hide_capture: false }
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
    eco: bool,
    saver: bool,
}

/// Окно снега на одном мониторе. rect — физические пиксели монитора.
#[derive(Clone)]
struct Overlay {
    label: String,
    rect: (i32, i32, i32, i32),
    primary: bool,
    full: bool,
}

struct State {
    prefs: Mutex<Prefs>,
    overlays: Mutex<Vec<Overlay>>,
    /// (на батарее, экономия заряда)
    power: Mutex<(bool, bool)>,
    menu: Mutex<Option<MenuRefs>>,
    gen: Mutex<u32>,
}

struct MenuRefs {
    pause: CheckMenuItem<Wry>,
    levels: Vec<CheckMenuItem<Wry>>,
    over: CheckMenuItem<Wry>,
    capture: CheckMenuItem<Wry>,
    autostart: CheckMenuItem<Wry>,
}

fn prefs_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("settings.json"))
}

fn load_prefs(app: &AppHandle) -> (Prefs, bool) {
    let Some(p) = prefs_path(app) else { return (Prefs::default(), true) };
    match std::fs::read_to_string(&p) {
        Ok(s) => {
            let mut p: Prefs = serde_json::from_str(&s).unwrap_or_default();
            if p.level as usize >= LEVELS.len() {
                p.level = 1;
            }
            (p, false)
        }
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
    let (eco, saver) = *st.power.lock().unwrap();
    let list = st.overlays.lock().unwrap().clone();
    for o in list {
        let msg = SetMsg { level: p.level, over: p.over, paused: p.paused, full: o.full, clear, toast: toast && o.primary, eco, saver };
        let _ = app.emit_to(o.label.as_str(), "snow:set", msg);
    }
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
        let _ = m.capture.set_checked(p.hide_capture);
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
    apply_capture(app);
    send(app, false, false);
}

fn apply_capture(app: &AppHandle) {
    let st = app.state::<State>();
    let hide = st.prefs.lock().unwrap().hide_capture;
    let labels: Vec<String> = st.overlays.lock().unwrap().iter().map(|o| o.label.clone()).collect();
    for l in labels {
        if let Some(w) = app.get_webview_window(&l) {
            if let Ok(h) = w.hwnd() {
                platform::exclude_from_capture(h.0 as isize, hide);
            }
        }
    }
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

/// Страница загрузилась — поставить окно точно на свой монитор, показать (без фокуса), клики насквозь.
#[tauri::command]
fn snow_ready(window: tauri::WebviewWindow) {
    let app = window.app_handle().clone();
    let ov = app.state::<State>().overlays.lock().unwrap().iter().find(|o| o.label == window.label()).cloned();
    let _ = window.set_ignore_cursor_events(true);
    if let (Ok(h), Some(o)) = (window.hwnd(), ov.as_ref()) {
        let own = h.0 as isize;
        platform::place(own, o.rect);
        platform::prepare_overlay(own, !o.full);
        platform::exclude_from_capture(own, app.state::<State>().prefs.lock().unwrap().hide_capture);
    }
    let _ = window.set_ignore_cursor_events(true);
    send(&app, false, false);
}

/// Замеры из страницы в тестовом режиме (SNOW_LOG=путь).
#[tauri::command]
fn snow_log(window: tauri::WebviewWindow, line: String) {
    if let Ok(path) = std::env::var("SNOW_LOG") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{} {line}", window.label());
        }
    }
}

// ── окна снега по мониторам ──────────────────────────────────────────────

/// Мониторы как (x, y, w, h, масштаб×100, основной).
fn monitors(app: &AppHandle) -> Vec<(i32, i32, i32, i32, u32, bool)> {
    let primary = app.primary_monitor().ok().flatten().map(|m| (*m.position(), *m.size()));
    let mut v: Vec<_> = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let (p, s) = (*m.position(), *m.size());
            let is_primary = primary.map(|(pp, ps)| pp == p && ps == s).unwrap_or(false);
            (p.x, p.y, s.width as i32, s.height as i32, (m.scale_factor() * 100.0).round() as u32, is_primary)
        })
        .filter(|m| m.2 > 0 && m.3 > 0)
        .collect();
    v.sort();
    v.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    if v.is_empty() {
        if let Some((p, s)) = primary {
            v.push((p.x, p.y, s.width as i32, s.height as i32, 100, true));
        }
    }
    if !v.iter().any(|m| m.5) {
        if let Some(first) = v.first_mut() {
            first.5 = true;
        }
    }
    v
}

/// Закрыть старые окна снега и открыть по одному на каждый монитор.
fn open_overlays(app: &AppHandle, first: bool) {
    let mons = monitors(app);
    let prefs = *app.state::<State>().prefs.lock().unwrap();
    let test = std::env::var("SNOW_TEST").is_ok();
    let gen = {
        let st = app.state::<State>();
        let mut g = st.gen.lock().unwrap();
        *g += 1;
        *g
    };
    let old: Vec<String> = app.state::<State>().overlays.lock().unwrap().drain(..).map(|o| o.label).collect();
    for l in old {
        if let Some(w) = app.get_webview_window(&l) {
            let _ = w.destroy();
        }
    }
    let mut fresh = Vec::new();
    for (i, &(x, y, w, h, scale, primary)) in mons.iter().enumerate() {
        let label = format!("snow-{gen}-{i}");
        let sf = (scale as f64 / 100.0).max(0.5);
        let init = format!(
            "window.__SNOW__ = {{ level: {}, over: {}, paused: {}, first: {}, test: {}, primary: {} }};",
            prefs.level,
            prefs.over,
            prefs.paused,
            (first || test) && primary,
            test,
            primary
        );
        // окно сначала невидимое; точное место в физических пикселях ставит snow_ready (place)
        let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
            .title("Snow")
            .initialization_script(&init)
            .additional_browser_args(
                "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-background-networking --disable-component-update --disable-sync --no-first-run",
            )
            .transparent(true)
            .decorations(false)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .focused(false)
            .visible(false)
            .position(x as f64 / sf, y as f64 / sf)
            .inner_size(w as f64 / sf, h as f64 / sf)
            .build();
        match built {
            Ok(win) => {
                let _ = win.set_ignore_cursor_events(true);
                fresh.push(Overlay { label, rect: (x, y, w, h), primary, full: false });
            }
            Err(e) => {
                eprintln!("snow window: {e}");
                if i == 0 && first {
                    // чаще всего — нет Microsoft Edge WebView2 (старая Windows 10, portable-версия)
                    if platform::ask_webview2() {
                        platform::open_url(WEBVIEW2_URL);
                    }
                    std::process::exit(1);
                }
            }
        }
    }
    *app.state::<State>().overlays.lock().unwrap() = fresh;
}

/// Фоновый поток (4 раза в секунду): полный экран и блокировка — прятать снег; раз в секунду поднимать окна
/// над остальными; раз в 2 с — батарея, место окон, смена мониторов.
fn watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut tick: u32 = 0;
        let mut layout = monitors(&app);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(250));
            tick = tick.wrapping_add(1);
            let locked = platform::locked();
            let list = app.state::<State>().overlays.lock().unwrap().clone();
            let mut changed = false;
            for o in &list {
                let Some(w) = app.get_webview_window(&o.label) else { continue };
                let Ok(h) = w.hwnd() else { continue };
                let own = h.0 as isize;
                let full = locked || platform::fullscreen(own);
                if full != o.full {
                    changed = true;
                    if let Some(x) = app.state::<State>().overlays.lock().unwrap().iter_mut().find(|x| x.label == o.label) {
                        x.full = full;
                    }
                    platform::show(own, !full);
                }
                if tick % 4 == 0 && !full {
                    platform::raise(own);
                }
                if tick % 8 == 0 && !full {
                    platform::place_if_moved(own, o.rect);
                }
            }
            if tick % 8 == 0 {
                let power = platform::power();
                let st = app.state::<State>();
                let mut g = st.power.lock().unwrap();
                if *g != power {
                    *g = power;
                    changed = true;
                }
            }
            if changed {
                send(&app, false, false);
            }
            if tick % 8 == 4 {
                let now = monitors(&app);
                if now != layout && !now.is_empty() {
                    layout = now;
                    // после смены мониторов дать Windows разложить окна, потом пересоздать снег
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    let a = app.clone();
                    let _ = app.run_on_main_thread(move || open_overlays(&a, false));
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
        .manage(State {
            prefs: Mutex::new(Prefs::default()),
            overlays: Mutex::new(Vec::new()),
            power: Mutex::new(platform::power()),
            menu: Mutex::new(None),
            gen: Mutex::new(0),
        })
        .invoke_handler(tauri::generate_handler![scan, snow_ready, snow_log])
        .setup(|app| {
            let handle = app.handle().clone();
            let (prefs, first) = load_prefs(&handle);
            *app.state::<State>().prefs.lock().unwrap() = prefs;
            if first {
                save_prefs(&handle, prefs);
            }
            // автозапуск включён, а exe переехал (portable-версию перенесли) — обновить путь
            platform::autostart_refresh();

            let title = MenuItem::with_id(app, "title", format!("Snow for Windows {VERSION}"), false, None::<&str>)?;
            let pause = CheckMenuItem::with_id(app, "pause", "Pause snow", true, prefs.paused, None::<&str>)?;
            let mut levels = Vec::new();
            for (i, name) in LEVELS.iter().enumerate() {
                levels.push(CheckMenuItem::with_id(app, format!("level:{i}"), *name, true, i as u8 == prefs.level, None::<&str>)?);
            }
            let level_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = levels.iter().map(|l| l as &dyn tauri::menu::IsMenuItem<Wry>).collect();
            let level_menu = Submenu::with_items(app, "Snowfall", true, &level_refs)?;
            let over = CheckMenuItem::with_id(app, "over", "Snowflakes over windows", true, prefs.over, None::<&str>)?;
            let capture = CheckMenuItem::with_id(app, "capture", "Hide from screenshots / streams", true, prefs.hide_capture, None::<&str>)?;
            let clear = MenuItem::with_id(app, "clear", "Clear all snow", true, None::<&str>)?;
            let autostart = CheckMenuItem::with_id(app, "autostart", "Start with Windows", true, platform::autostart_get(), None::<&str>)?;
            let follow = MenuItem::with_id(app, "follow", "More from swwezo ❄", true, None::<&str>)?;
            let updates = MenuItem::with_id(app, "updates", "Check for updates", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let s1 = PredefinedMenuItem::separator(app)?;
            let s2 = PredefinedMenuItem::separator(app)?;
            let s3 = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(
                app,
                &[&title, &s1, &pause, &level_menu, &over, &capture, &clear, &s2, &autostart, &follow, &updates, &s3, &quit],
            )?;
            *app.state::<State>().menu.lock().unwrap() = Some(MenuRefs { pause, levels, over, capture, autostart });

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
                        "capture" => update(app, |p| p.hide_capture = !p.hide_capture),
                        "clear" => send(app, true, false),
                        "autostart" => {
                            platform::autostart_set(!platform::autostart_get());
                            sync_menu(app);
                        }
                        "follow" => platform::open_url(FOLLOW_URL),
                        "updates" => platform::open_url(UPDATES_URL),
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

            open_overlays(&handle, first);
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
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows_sys::Win32::System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
    };
    use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_SWITCHDESKTOP};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, ShellExecuteW, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Неизменное про окно: класс и процесс — спрашиваем один раз (и перепроверяем раз в 10 с:
    /// номер закрытого окна Windows может отдать новому).
    #[derive(Clone)]
    struct Info {
        class: String,
        pid: u32,
        cloaked: bool,
        cloaked_at: Instant,
        born: Instant,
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

    fn overlap(a: &RECT, b: &RECT) -> i64 {
        let w = (a.right.min(b.right) - a.left.max(b.left)).max(0) as i64;
        let h = (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0) as i64;
        w * h
    }

    /// Окна сверху вниз по глубине, которые держат снег (и закрывают снег окон под ними), и панель задач
    /// этого монитора.
    pub fn scan(own: isize) -> Scan {
        let mut list: Vec<isize> = Vec::with_capacity(256);
        unsafe { EnumWindows(Some(collect), &mut list as *mut Vec<isize> as LPARAM) };
        let me = unsafe { GetCurrentProcessId() };
        let mon = own_rect(own);
        let (mw, mh) = ((mon.right - mon.left).max(1), (mon.bottom - mon.top).max(1));
        let mut out = Scan { ox: mon.left, oy: mon.top, ..Default::default() };
        let mut bar_area = 0i64;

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
            let fresh = || {
                let mut pid = 0u32;
                unsafe { GetWindowThreadProcessId(h, &mut pid) };
                Info { class: class_of(h), pid, cloaked: is_cloaked(h), cloaked_at: now, born: now }
            };
            let info = cache.entry(hi).or_insert_with(fresh);
            if now.duration_since(info.born).as_secs() >= 10 {
                *info = fresh();
            } else if now.duration_since(info.cloaked_at).as_millis() > 400 {
                info.cloaked = is_cloaked(h);
                info.cloaked_at = now;
            }
            if info.pid == me || info.cloaked {
                continue;
            }
            let class = info.class.clone();
            if class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd" {
                // панель задач того монитора, с которым пересекается больше всего
                if let Some(r) = frame(h) {
                    let a = overlap(&r, &mon);
                    if a > bar_area {
                        bar_area = a;
                        out.bar = Some(R { id: "bar".into(), x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top, max: false });
                    }
                }
                continue;
            }
            if matches!(
                class.as_str(),
                "Progman" | "WorkerW" | "NotifyIconOverflowWindow" | "Windows.UI.Core.CoreWindow"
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
            // не пересекается с этим монитором
            if overlap(&r, &mon) == 0 {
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

    /// Игра / видео / презентация на весь экран этого монитора.
    pub fn fullscreen(own: isize) -> bool {
        let mut st = 0;
        let shell_ok = unsafe { SHQueryUserNotificationState(&mut st) } == 0;
        let d3d = shell_ok && st == QUNS_RUNNING_D3D_FULL_SCREEN;
        let shell_busy = shell_ok && (d3d || st == QUNS_PRESENTATION_MODE || st == QUNS_BUSY);
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() || fg as isize == own {
            return d3d;
        }
        let class = class_of(fg);
        if class == "Progman" || class == "WorkerW" || class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd" {
            return false;
        }
        let mon = own_rect(own);
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if unsafe { GetWindowRect(fg, &mut r) } == 0 {
            return d3d;
        }
        let covers = r.left <= mon.left && r.top <= mon.top && r.right >= mon.right && r.bottom >= mon.bottom;
        let zoomed = unsafe { IsZoomed(fg) } != 0;
        // развёрнутое обычное окно (с заголовком) — не полный экран; без заголовка на весь монитор — полный
        let style = unsafe { GetWindowLongPtrW(fg, GWL_STYLE) } as u32;
        let captioned = style & WS_CAPTION == WS_CAPTION;
        // эксклюзивный полный экран (D3D): прятать на мониторе, где стоит игра (центр монитора внутри её окна)
        let (cx, cy) = ((mon.left + mon.right) / 2, (mon.top + mon.bottom) / 2);
        let on_this = cx >= r.left && cx < r.right && cy >= r.top && cy < r.bottom;
        (covers && (!zoomed || !captioned)) || (covers && shell_busy) || (d3d && on_this)
    }

    /// Экран блокировки, окно UAC или выход из сеанса: рабочий стол ввода недоступен — снег не нужен.
    pub fn locked() -> bool {
        unsafe {
            let d = OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP);
            if d.is_null() {
                return true;
            }
            CloseDesktop(d);
            false
        }
    }

    /// (работает от батареи, включена экономия заряда)
    pub fn power() -> (bool, bool) {
        let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        if unsafe { GetSystemPowerStatus(&mut s) } == 0 {
            return (false, false);
        }
        (s.ACLineStatus == 0, s.SystemStatusFlag == 1)
    }

    /// Поставить окно ровно на монитор (физические пиксели). Дважды: переход на монитор с другим масштабом
    /// присылает WM_DPICHANGED, и окно само меняет размер — второй вызов возвращает нужный.
    pub fn place(own: isize, (x, y, w, h): (i32, i32, i32, i32)) {
        for _ in 0..2 {
            unsafe { SetWindowPos(own as HWND, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
        }
    }

    pub fn place_if_moved(own: isize, rect: (i32, i32, i32, i32)) {
        let r = own_rect(own);
        if (r.left, r.top, r.right - r.left, r.bottom - r.top) != rect {
            place(own, rect);
        }
    }

    /// Стили оверлея: не в Alt+Tab, не берёт фокус; NonRudeHWND — чтобы Explorer не считал его
    /// полноэкранным приложением (иначе глушит уведомления и путает развёрнутые окна).
    pub fn prepare_overlay(own: isize, visible: bool) {
        let h = own as HWND;
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST) as isize);
            let name = w("NonRudeHWND");
            SetPropW(h, name.as_ptr(), 1usize as *mut c_void);
        }
        show(own, visible);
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

    /// Не попадать на скриншоты, запись экрана и стримы (Windows 10 2004+; на старых — просто не сработает).
    pub fn exclude_from_capture(own: isize, on: bool) {
        unsafe { SetWindowDisplayAffinity(own as HWND, if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) };
    }

    pub fn open_url(url: &str) {
        let (op, u) = (w("open"), w(url));
        unsafe { ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), u.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    }

    /// Окно снега не создалось — предложить поставить WebView2. true — человек согласился.
    pub fn ask_webview2() -> bool {
        let text = w("Snow for Windows needs Microsoft Edge WebView2 Runtime, and it isn't installed on this PC.\n\nOpen the free download from Microsoft?");
        let cap = w("Snow for Windows");
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), cap.as_ptr(), MB_OKCANCEL | MB_ICONINFORMATION) == IDOK }
    }

    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const NAME: &str = "SnowForWindows";

    fn autostart_value() -> Option<String> {
        let (k, n) = (w(RUN), w(NAME));
        let mut buf = vec![0u16; 1024];
        let mut size: u32 = (buf.len() * 2) as u32;
        let r = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr() as *mut c_void, &mut size)
        };
        if r != 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..len]))
    }

    pub fn autostart_get() -> bool {
        autostart_value().is_some()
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

    /// Автозапуск указывает на exe, которого больше нет, — переписать на текущий.
    pub fn autostart_refresh() {
        if let Some(v) = autostart_value() {
            let path = v.trim().trim_matches('"');
            if !std::path::Path::new(path).exists() {
                autostart_set(true);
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
    pub fn locked() -> bool {
        false
    }
    pub fn power() -> (bool, bool) {
        (false, false)
    }
    pub fn place(_own: isize, _r: (i32, i32, i32, i32)) {}
    pub fn place_if_moved(_own: isize, _r: (i32, i32, i32, i32)) {}
    pub fn prepare_overlay(_own: isize, _visible: bool) {}
    pub fn show(_own: isize, _on: bool) {}
    pub fn raise(_own: isize) {}
    pub fn exclude_from_capture(_own: isize, _on: bool) {}
    pub fn open_url(_url: &str) {}
    pub fn ask_webview2() -> bool {
        false
    }
    pub fn autostart_get() -> bool {
        false
    }
    pub fn autostart_set(_on: bool) {}
    pub fn autostart_refresh() {}
}
