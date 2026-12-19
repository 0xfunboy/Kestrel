use super::*;
use kestrel_platform::{MonitorEvent, start_monitor};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{PhysicalPosition, PhysicalSize, WebviewWindow, WindowEvent};
use tokio::sync::broadcast::error::RecvError;

pub(super) fn message(text: &str) {
    #[cfg(windows)]
    unsafe {
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            windows_sys::w!("Kestrel"),
            0,
        );
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
}

/// Keep the kernel handle until process exit. Never install two sets of hooks.
pub(super) fn first_instance() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let handle = CreateMutexW(
            std::ptr::null(),
            0,
            windows_sys::w!("Local\\xyz.airewardrop.kestrel.desktop"),
        );
        if handle.is_null() {
            message(tr!(
                "Could not check if Kestrel is already running.",
                "Impossibile inizializzare il controllo di istanza."
            ));
            return false;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            message(tr!(
                "Kestrel is already running. Open the bar from the notification area.",
                "Kestrel è già in esecuzione. Apri la barra dall'area di notifica."
            ));
            return false;
        }
    }
    true
}

fn window(app: &AppHandle, name: &str) -> Result<WebviewWindow, String> {
    app.get_webview_window(name).ok_or_else(|| {
        tr_format!(
            "Window {name} is unavailable",
            "Finestra {name} non disponibile"
        )
    })
}

fn position_bar(hud: &WebviewWindow, height: u32, initial: bool) -> tauri::Result<()> {
    let Some(mon) = (if initial {
        hud.primary_monitor()?
    } else {
        hud.current_monitor()?
    }) else {
        return Ok(());
    };
    let area = mon.work_area();
    let width = ((660. * mon.scale_factor()).round() as u32).min(area.size.width);
    let height = ((height as f64 * mon.scale_factor()).round() as u32).min(area.size.height);
    let x = area.position.x;
    let y = area.position.y;
    let max_x = x + (area.size.width - width) as i32;
    let max_y = y + (area.size.height - height) as i32;
    let (left, top) = if initial {
        (x + (max_x - x) / 2, (max_y - 12).max(y))
    } else {
        let pos = hud.outer_position()?;
        let bottom = pos.y + hud.outer_size()?.height as i32;
        (
            pos.x.clamp(x, max_x),
            (bottom - height as i32).clamp(y, max_y),
        )
    };
    hud.set_size(PhysicalSize::new(width, height))?;
    hud.set_position(PhysicalPosition::new(left, top))
}

#[tauri::command]
pub(super) fn resize_hud(window: WebviewWindow, height: u32) -> Result<(), String> {
    position_bar(&window, height.clamp(80, 300), false).map_err(|e| e.to_string())
}

// Keep the full card and the smaller, bottom-anchored HUD away from the
// proposed pointer path. Native hit testing remains mandatory at dispatch.
fn card_position(
    [left, top, right, bottom]: [i32; 4],
    [width, height]: [i32; 2],
    (x, y): (i32, i32),
    [(ax, ay), (bx, by)]: [(i32, i32); 2],
) -> (i32, i32) {
    let max_x = right - width;
    let max_y = bottom - height;
    let current = (x.clamp(left, max_x), y.clamp(top, max_y));
    let clear = |&(x, y): &(i32, i32)| {
        ax.max(bx) < x || ax.min(bx) >= x + width || ay.max(by) < y || ay.min(by) >= y + height
    };
    [
        current,
        (current.0, top),
        (current.0, max_y),
        (left, current.1),
        (max_x, current.1),
    ]
    .into_iter()
    .find(clear)
    .unwrap_or(current)
}

pub(super) fn prepare_confirmation(
    hud: &WebviewWindow,
    path: [(i32, i32); 2],
) -> tauri::Result<()> {
    let Some(mon) = hud.current_monitor()? else {
        return Ok(());
    };
    let area = mon.work_area();
    let (x, y) = (area.position.x, area.position.y);
    let bounds = [
        x,
        y,
        x + area.size.width as i32,
        y + area.size.height as i32,
    ];
    let pos = hud.outer_position()?;
    let size = hud.outer_size()?;
    let height = ((300. * mon.scale_factor()).round() as u32).min(area.size.height) as i32;
    let width = size.width.min(area.size.width) as i32;
    let current = (pos.x, pos.y + size.height as i32 - height);
    let (left, top) = card_position(bounds, [width, height], current, path);
    // The WebView asks for its full height when it receives the prompt.
    // Move only its anchor here, so an undelivered prompt cannot enlarge it.
    hud.set_position(PhysicalPosition::new(
        left,
        top + height - size.height as i32,
    ))
}

#[test]
fn confirmation_clears_the_pointer_path_even_on_a_secondary_display() {
    let work = [-1600, -100, 0, 900];
    let card = [990, 450];
    let pos = (-1295, 438);
    assert_eq!(
        card_position(work, card, pos, [(-700, 840); 2]),
        (-1295, -100)
    );
    assert_eq!(
        card_position(work, card, pos, [(-700, 480); 2]),
        (-1295, -100)
    );
    assert_eq!(
        card_position(work, card, pos, [(-700, 500), (-300, 700)]),
        (-1295, -100)
    );
    assert_eq!(card_position(work, card, pos, [(100, 840); 2]), pos);
    assert_eq!(
        card_position(work, card, (-1295, -100), [(-700, 0); 2]),
        (-1295, 450)
    );
}

pub(super) fn position_overlay(
    app: &AppHandle,
    state: &Shared,
    display: u32,
) -> Result<(), String> {
    let overlay = window(app, "overlay")?;
    let Some(mon) = state
        .engine
        .displays()
        .into_iter()
        .find(|d| d.id == display)
    else {
        let _ = overlay.hide();
        return Err(tr!(
            "The selected display is unavailable.",
            "Lo schermo selezionato non è disponibile."
        )
        .into());
    };
    let origin = [mon.origin_x, mon.origin_y];
    overlay
        .set_position(PhysicalPosition::new(origin[0], origin[1]))
        .map_err(|e| e.to_string())?;
    overlay
        .set_size(PhysicalSize::new(mon.width, mon.height))
        .map_err(|e| e.to_string())?;
    *state.overlay_origin.lock().unwrap() = origin;
    let _ = app.emit_to("overlay", "kestrel:overlay-origin", origin);
    if !state.self_test {
        overlay.show().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub(super) fn open_settings(app: AppHandle) -> Result<(), String> {
    let settings = window(&app, "settings")?;
    settings.show().map_err(|e| e.to_string())?;
    settings.set_focus().map_err(|e| e.to_string())?;
    let _ = app.emit_to("settings", "kestrel:settings-opened", ());
    Ok(())
}

fn show_bar(app: &AppHandle) {
    if let Some(hud) = app.get_webview_window("hud") {
        let _ = hud.show();
        let _ = hud.unminimize();
        let _ = hud.set_focus();
    }
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let hud = MenuItem::with_id(
        app,
        "hud",
        tr!("Show or hide bar", "Mostra o nascondi barra"),
        true,
        None::<&str>,
    )?;
    let live = MenuItem::with_id(
        app,
        "live",
        tr!("Gemini Live · start or stop", "Gemini Live · avvia o ferma"),
        true,
        None::<&str>,
    )?;
    let settings = MenuItem::with_id(
        app,
        "settings",
        tr!("Settings…", "Impostazioni…"),
        true,
        None::<&str>,
    )?;
    let stop = MenuItem::with_id(
        app,
        "stop",
        tr!("Stop everything (Esc × 2)", "Ferma tutto (Esc × 2)"),
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(
        app,
        "quit",
        tr!("Quit Kestrel", "Esci da Kestrel"),
        true,
        None::<&str>,
    )?;
    Menu::with_items(app, &[&hud, &live, &settings, &stop, &quit])
}

pub(super) fn refresh_language(app: &AppHandle) -> tauri::Result<()> {
    app.emit_to(
        "overlay",
        "kestrel:language",
        kestrel_protocol::Language::current(),
    )?;
    if let Some(settings) = app.get_webview_window("settings") {
        settings.set_title(tr!(
            "Kestrel — Control Center",
            "Kestrel — Centro di controllo"
        ))?;
    }
    if let Some(tray) = app.tray_by_id("kestrel") {
        tray.set_menu(Some(tray_menu(app)?))?;
    }
    Ok(())
}

fn tray(app: &AppHandle, state: Shared) -> tauri::Result<()> {
    let menu = tray_menu(app)?;
    let mut builder = TrayIconBuilder::with_id("kestrel")
        .tooltip("Kestrel")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, ev| match ev.id.as_ref() {
            "hud" => {
                if let Some(w) = app.get_webview_window("hud") {
                    if w.is_visible().unwrap_or(false)
                        && state.session.lock().unwrap().active.is_none()
                    {
                        let _ = w.hide();
                    } else {
                        show_bar(app);
                    }
                }
            }
            "live" => {
                show_bar(app);
                let _ = app.emit_to("hud", "kestrel:trigger-live", ());
            }
            "settings" => {
                let _ = open_settings(app.clone());
            }
            "stop" => session::stop(app, &state),
            "quit" => {
                session::stop(app, &state);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                show_bar(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn install_monitor(app: AppHandle, state: Shared) {
    kestrel_platform::activate_ptt(state.session.lock().unwrap().ptt_available());
    let emergency = Arc::new(AtomicBool::new(false));
    let mut events = match start_monitor(emergency.clone()) {
        Ok(events) => events,
        Err(e) => {
            state.error(&app, e);
            return;
        }
    };
    state.monitor_available.store(true, Ordering::Release);
    tauri::async_runtime::spawn(async move {
        loop {
            let event = events.recv().await;
            if emergency.swap(false, Ordering::SeqCst)
                && !matches!(event, Ok(MonitorEvent::KillSwitch))
            {
                session::stop(&app, &state);
                events = events.resubscribe();
                continue;
            }
            match event {
                Ok(MonitorEvent::KillSwitch) => session::stop(&app, &state),
                Ok(MonitorEvent::UserTakeover) => session::takeover(&app, &state),
                Ok(MonitorEvent::PttDown) => {
                    let enabled = state.session.lock().unwrap().ptt_available();
                    if enabled {
                        if let Err(e) = session::begin_ptt(&app, &state) {
                            state.error(&app, e);
                        } else if let Some(hud) = app.get_webview_window("hud") {
                            let _ = hud.show();
                        }
                    }
                }
                Ok(MonitorEvent::PttUp) => session::end_ptt(&state),
                Err(RecvError::Lagged(_)) => {
                    // A missed PTT-up or stop must never leave the mic running.
                    session::stop(&app, &state);
                    events = events.resubscribe();
                }
                Err(RecvError::Closed) => {
                    state.monitor_available.store(false, Ordering::Release);
                    session::stop(&app, &state);
                    state.error(
                        &app,
                        tr!(
                            "Shortcuts disconnected. Restart Kestrel.",
                            "Scorciatoie disconnesse. Riavvia Kestrel."
                        )
                        .into(),
                    );
                    let _ = app.emit("kestrel:settings-changed", ());
                    break;
                }
            }
        }
    });
}

// Throttling WM_MOUSEMOVE dropped the final position after a short movement.
// Sample the current hardware position, including movement produced by Drive.
// Keep this independent from the emergency keyboard hook.
fn follow_cursor(app: AppHandle, state: Shared) {
    tauri::async_runtime::spawn(async move {
        let mut last = None;
        let mut last_change = tokio::time::Instant::now();
        loop {
            let enabled = state.session.lock().unwrap().config.avatar_follow_cursor;
            let position = enabled.then(|| state.engine.cursor_pos());
            let origin = *state.overlay_origin.lock().unwrap();
            let snapshot = (origin, position);
            if last != Some(snapshot) || last_change.elapsed() >= Duration::from_secs(2) {
                let data = position.map(|(x, y)| serde_json::json!({"x":x,"y":y}));
                if app
                    .emit_to("overlay", "kestrel:cursor-position", data)
                    .is_ok()
                {
                    last = Some(snapshot);
                    last_change = tokio::time::Instant::now();
                }
            }
            let interval = if !enabled {
                150
            } else if last_change.elapsed() > Duration::from_millis(250) {
                32
            } else {
                15
            };
            tokio::time::sleep(Duration::from_millis(interval)).await;
        }
    });
}

pub(super) fn setup(app: &AppHandle, state: Shared) -> Result<(), Box<dyn std::error::Error>> {
    let hud = window(app, "hud")?;
    let overlay = window(app, "overlay")?;
    let settings = window(app, "settings")?;
    refresh_language(app)?;
    let tracked_state = state.clone();
    let tracked_app = app.clone();
    let tracked_window = overlay.clone();
    overlay.on_window_event(move |event| {
        if matches!(
            event,
            WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. }
        ) && let Ok(pos) = tracked_window.inner_position()
        {
            let origin = [pos.x, pos.y];
            *tracked_state.overlay_origin.lock().unwrap() = origin;
            let _ = tracked_app.emit_to("overlay", "kestrel:overlay-origin", origin);
        }
    });
    // Never show a full-monitor window before making it click-through.
    overlay.set_ignore_cursor_events(true)?;
    let protected = protect_windows(&state, app, [&hud, &settings, &overlay])?;
    state.capture_protected.store(protected, Ordering::Release);
    position_bar(&hud, 108, true)?;
    let display = state.session.lock().unwrap().config.display_id;
    if let Err(e) = position_overlay(app, &state, display) {
        state.error(app, e);
    }
    if state.self_test {
        self_test(app.clone(), protected);
        return Ok(());
    }

    configure_desktop(app, state, hud, settings)
}

fn protect_windows(
    state: &Shared,
    app: &AppHandle,
    windows: [&WebviewWindow; 3],
) -> tauri::Result<bool> {
    #[cfg(windows)]
    let mut protected = true;
    #[cfg(windows)]
    for w in windows {
        if let Err(e) = state
            .engine
            .exclude_window_from_capture(w.hwnd()?.0 as isize)
        {
            state.log(
                app,
                tr_format!(
                    "Screen capture protection · {} · {e}",
                    "Protezione cattura · {} · {e}",
                    w.label()
                ),
            );
            protected = false;
        }
    }
    #[cfg(not(windows))]
    let protected = {
        let _ = (state, app, windows);
        false
    };
    Ok(protected)
}

fn configure_desktop(
    app: &AppHandle,
    state: Shared,
    hud: WebviewWindow,
    settings: WebviewWindow,
) -> Result<(), Box<dyn std::error::Error>> {
    let sw = settings.clone();
    let bar_for_settings = hud.clone();
    let setup_state = state.clone();
    settings.on_window_event(move |event| {
        if let WindowEvent::Focused(focused) = event {
            let idle = setup_state.session.lock().unwrap().active.is_none();
            // On smaller screens the floating bar would cover Save and Test.
            let _ = bar_for_settings.set_always_on_top(!focused || !idle);
        }
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = sw.emit_to("settings", "kestrel:settings-hidden", ());
            let _ = sw.hide();
            let _ = bar_for_settings.set_always_on_top(true);
        }
    });
    let bar = hud.clone();
    let st = state.clone();
    hud.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            session::stop(bar.app_handle(), &st);
            let _ = bar.hide();
        }
    });
    tray(app, state.clone())?;
    install_monitor(app.clone(), state.clone());
    follow_cursor(app.clone(), state.clone());
    hud.show()?;
    let needs_setup = state.session.lock().unwrap().setup_required;
    if needs_setup {
        open_settings(app.clone())?;
    }
    Ok(())
}

// The release binary can verify actual WebView2 asset loading, CSP, event
// delivery, IPC, layout and capture exclusion without user settings or devices.
fn self_test(app: AppHandle, protected: bool) {
    tauri::async_runtime::spawn(async move {
        let code = async {
            for (index,name) in ["hud","overlay","settings"].into_iter().enumerate() {
                let w = app.get_webview_window(name).ok_or(10)?;
                wait_js(&w,"document.documentElement.dataset.ready === 'true'").await.map_err(|_|11+index as i32)?;
            }
            let hud = app.get_webview_window("hud").ok_or(10)?;
            hud.eval("window.__TAURI__.core.invoke('set_mode',{mode:'guide'}).then(m=>window.modeProbe=m)").map_err(|_|21)?;
            wait_js(&hud,"window.modeProbe === 'guide' && document.querySelectorAll('#modeSelect button').length === 4 && document.querySelector('#modeSelect button[aria-pressed=true]')?.value === 'guide'").await.map_err(|_|21)?;
            let settings = app.get_webview_window("settings").ok_or(10)?;
            settings.eval("window.__TAURI__.core.invoke('test_vision').catch(e=>window.diagnostic=String(e))").map_err(|_|22)?;
            wait_js(&settings,"window.diagnostic === 'Diagnostics in progress' && document.documentElement.lang === 'en' && document.getElementById('language').value === 'en'").await.map_err(|_|22)?;
            check_language(&app, &settings, &hud).await.map_err(|_|26)?;
            let origin = hud.outer_position().map_err(|_|23)?;
            let size = hud.outer_size().map_err(|_|23)?;
            let target = (origin.x + size.width as i32 / 2, origin.y + size.height as i32 / 2);
            prepare_confirmation(&hud, [target; 2]).map_err(|_|23)?;
            app.emit_to("hud","kestrel:confirm-request",kestrel_protocol::ConfirmRequest{
                id:"smoke".into(),command:"click 500 500".into(),reason:"Test".into(),risk:None,countdown_s:60,
            }).map_err(|_|14)?;
            wait_js(&hud,"!document.getElementById('confirmCard').hidden && innerHeight >= 295 && document.getElementById('denyBtn').getBoundingClientRect().bottom <= innerHeight").await.map_err(|_|15)?;
            let pos = hud.outer_position().map_err(|_|23)?;
            let size = hud.outer_size().map_err(|_|23)?;
            if (pos.x..pos.x + size.width as i32).contains(&target.0)
                && (pos.y..pos.y + size.height as i32).contains(&target.1) {return Err(23);}
            app.emit_to("hud","kestrel:confirm-closed","smoke").map_err(|_|16)?;
            wait_js(&hud,"document.getElementById('confirmCard').hidden && innerHeight <= 110").await.map_err(|_|17)?;
            let overlay = app.get_webview_window("overlay").ok_or(10)?;
            overlay.eval("window.__TAURI__.core.invoke('set_mode',{mode:'guide'}).then(()=>window.aclCheck=false,()=>window.aclCheck=true)").map_err(|_|18)?;
            wait_js(&overlay,"window.aclCheck === true").await.map_err(|_|19)?;
            check_overlay(&app,&overlay).await?;
            if !protected {return Err(20);}
            Ok::<(),i32>(())
        }.await;
        app.exit(code.err().unwrap_or(0));
    });
}

// Exercise the real WebViews with an in-memory profile. The self-test must
// never overwrite the user's settings, register hotkeys or access the network.
async fn check_language(
    app: &AppHandle,
    settings: &WebviewWindow,
    hud: &WebviewWindow,
) -> Result<(), ()> {
    use kestrel_protocol::Language;
    let overlay = app.get_webview_window("overlay").ok_or(())?;
    for (language, code, title, mode, error) in [
        (
            Language::Italian,
            "it",
            "Connessione",
            "Guida",
            "Diagnostica in corso",
        ),
        (
            Language::English,
            "en",
            "Connection",
            "Guide",
            "Diagnostics in progress",
        ),
    ] {
        app.state::<Shared>()
            .session
            .lock()
            .unwrap()
            .config
            .language = language;
        language.activate();
        refresh_language(app).map_err(|_| ())?;
        tray_menu(app).map_err(|_| ())?;
        app.emit("kestrel:settings-changed", ()).map_err(|_| ())?;
        settings.eval("window.diagnostic = null; document.getElementById('discard').click(); window.__TAURI__.core.invoke('test_vision').catch(e => window.diagnostic = String(e))").map_err(|_| ())?;
        wait_js(settings, &format!("document.documentElement.lang === '{code}' && document.getElementById('connectionTitle').textContent === '{title}' && window.diagnostic === '{error}'")).await?;
        wait_js(hud, &format!("document.documentElement.lang === '{code}' && document.querySelector('#modeSelect button[value=guide]').textContent.trim() === '{mode}'")).await?;
        wait_js(
            &overlay,
            &format!("document.documentElement.lang === '{code}'"),
        )
        .await?;
    }
    Ok(())
}

// Inspect the WebView's own canvas without capturing the user's desktop.
async fn check_overlay(app: &AppHandle, overlay: &WebviewWindow) -> Result<(), i32> {
    let state = app.state::<Shared>().inner().clone();
    let displays = state.engine.displays();
    if displays.is_empty() {
        return Err(24);
    }
    for screen in displays {
        position_overlay(app, &state, screen.id).map_err(|_| 24)?;
        let w = screen.width as i32;
        let h = screen.height as i32;
        wait_js(
            overlay,
            &format!("stage.width === {w} && stage.height === {h}"),
        )
        .await
        .map_err(|_| 24)?;
        let origin = overlay.inner_position().map_err(|_| 24)?;
        if (origin.x, origin.y) != (screen.origin_x, screen.origin_y) {
            return Err(24);
        }
        for (event, kind, x, y) in [
            ("cursor-position", "cursor", w / 2, h / 2),
            ("cursor-position", "cursor", w - 1, h - 1),
            ("cursor-position", "cursor", 0, 0),
            ("avatar-target", "confirm", w * 3 / 4, h / 3),
        ] {
            app.emit_to(
                "overlay",
                format!("kestrel:{event}").as_str(),
                serde_json::json!({"x":origin.x+x,"y":origin.y+y}),
            )
            .map_err(|_| 25)?;
            if kind == "confirm" {
                app.emit_to("overlay", "kestrel:avatar-state", "waiting-confirm")
                    .map_err(|_| 25)?;
            }
            let assertion = format!(
                r#"(() => {{
                const c=document.getElementById('stage'), d=c.dataset;
                if(d.kind!=='{kind}' || +d.x!=={x} || +d.y!=={y}) return false;
                const r=Math.round(12*devicePixelRatio);
                const a=(i,j)=>c.getContext('2d').getImageData(i,j,1,1).data[3];
                return a({x},{y})===0 && [[r,0],[-r,0],[0,r],[0,-r]].every(([dx,dy])=>{{
                    const i={x}+dx,j={y}+dy;
                    return i<0 || j<0 || i>=c.width || j>=c.height || a(i,j)>160;
                }});
            }})()"#
            );
            wait_js(overlay, &assertion).await.map_err(|_| 25)?;
        }
        app.emit_to("overlay", "kestrel:avatar-state", "idle")
            .map_err(|_| 25)?;
        println!(
            "Overlay {}x{}, {:.0}% DPI, cursor and target passed",
            w,
            h,
            screen.scale * 100.
        );
    }
    Ok(())
}

async fn wait_js(w: &WebviewWindow, condition: &str) -> Result<(), ()> {
    tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            let (tx, mut rx) = tokio::sync::mpsc::channel(1);
            w.eval_with_callback(condition, move |json| {
                let _ = tx.try_send(json);
            })
            .map_err(|_| ())?;
            if rx.recv().await.as_deref() == Some("true") {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .map_err(|_| ())?
}
