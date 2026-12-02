use tauri::utils::config::WindowConfig;
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, Runtime, Url, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};

use crate::error::report;

pub const MAIN: &str = "main";
pub const INCOMING: &str = "incoming";

const INCOMING_ROUTE: &str = "index.html#/incoming";
const INCOMING_TITLE: &str = "Incoming call";
const INCOMING_WIDTH: f64 = 400.0;
const INCOMING_HEIGHT: f64 = 152.0;
const INCOMING_MARGIN: f64 = 16.0;
const SETTINGS_SCRIPT: &str = "window.location.hash = '#/settings/accounts';";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl LogicalRect {
    fn from_physical(position: PhysicalPosition<i32>, size: PhysicalSize<u32>, scale: f64) -> Self {
        LogicalRect {
            x: f64::from(position.x) / scale,
            y: f64::from(position.y) / scale,
            width: f64::from(size.width) / scale,
            height: f64::from(size.height) / scale,
        }
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub bounds: LogicalRect,
    pub work_area: LogicalRect,
    pub scale: f64,
}

impl Screen {
    fn of(monitor: &Monitor) -> Screen {
        let scale = monitor.scale_factor();
        let work_area = monitor.work_area();
        Screen {
            bounds: LogicalRect::from_physical(*monitor.position(), *monitor.size(), scale),
            work_area: LogicalRect::from_physical(work_area.position, work_area.size, scale),
            scale,
        }
    }
}

pub fn panel_position(
    cursor: Option<PhysicalPosition<f64>>,
    primary: &Screen,
    screens: &[Screen],
    panel_width: f64,
    margin: f64,
) -> (f64, f64) {
    let pointed = cursor.and_then(|cursor| {
        let x = cursor.x / primary.scale;
        let y = cursor.y / primary.scale;
        screens.iter().find(|screen| screen.bounds.contains(x, y))
    });
    let area = pointed.unwrap_or(primary).work_area;
    let x = area.x + area.width - panel_width - margin;
    (x.max(area.x), area.y + margin)
}

pub fn navigation_allowed(url: &Url, dev_url: Option<&Url>) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let same = |scheme: &str, host: &str, port: Option<u16>| {
        url.scheme() == scheme
            && url
                .host_str()
                .is_some_and(|actual| actual.eq_ignore_ascii_case(host))
            && url.port_or_known_default() == port
    };
    same("tauri", "localhost", None)
        || dev_url.is_some_and(|dev| {
            dev.host_str()
                .is_some_and(|host| same(dev.scheme(), host, dev.port_or_known_default()))
        })
}

pub fn active_dev_url(dev: bool, dev_url: Option<&Url>) -> Option<Url> {
    if dev { dev_url.cloned() } else { None }
}

pub fn new_window_response<R: Runtime>() -> NewWindowResponse<R> {
    NewWindowResponse::Deny
}

pub fn incoming_config(position: Option<(f64, f64)>) -> WindowConfig {
    let (x, y) = match position {
        Some((x, y)) => (Some(x), Some(y)),
        None => (None, None),
    };
    WindowConfig {
        label: INCOMING.to_owned(),
        url: WebviewUrl::App(INCOMING_ROUTE.into()),
        title: INCOMING_TITLE.to_owned(),
        width: INCOMING_WIDTH,
        height: INCOMING_HEIGHT,
        x,
        y,
        center: position.is_none(),
        resizable: false,
        maximizable: false,
        minimizable: false,
        decorations: false,
        shadow: true,
        always_on_top: true,
        visible_on_all_workspaces: true,
        skip_taskbar: true,
        focus: false,
        accept_first_mouse: true,
        ..WindowConfig::default()
    }
}

fn guarded<'a, R: Runtime>(
    builder: WebviewWindowBuilder<'a, R, AppHandle<R>>,
    app: &AppHandle<R>,
    label: &'static str,
) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
    let dev_url = active_dev_url(tauri::is_dev(), app.config().build.dev_url.as_ref());
    builder
        .devtools(cfg!(debug_assertions))
        .on_navigation(move |url| {
            let allowed = navigation_allowed(url, dev_url.as_ref());
            if !allowed {
                report(
                    label,
                    &format_args!("navigation to a {} URL denied", url.scheme()),
                );
            }
            allowed
        })
        .on_new_window(move |url, _features| {
            report(
                label,
                &format_args!("new window for a {} URL denied", url.scheme()),
            );
            new_window_response()
        })
}

pub fn create_main<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<WebviewWindow<R>> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN)
        .cloned()
        .ok_or(tauri::Error::WindowNotFound)?;
    guarded(WebviewWindowBuilder::from_config(app, &config)?, app, MAIN).build()
}

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(MAIN) else {
        report("show main window", &"the main window is missing");
        return;
    };
    let steps = [
        ("unminimize main window", window.unminimize()),
        ("show main window", window.show()),
        ("focus main window", window.set_focus()),
    ];
    for (step, result) in steps {
        if let Err(error) = result {
            report(step, &error);
        }
    }
}

pub fn open_settings<R: Runtime>(app: &AppHandle<R>) {
    show_main(app);
    if let Some(window) = app.get_webview_window(MAIN)
        && let Err(error) = window.eval(SETTINGS_SCRIPT)
    {
        report("open settings", &error);
    }
}

fn incoming_placement<R: Runtime>(app: &AppHandle<R>) -> Option<(f64, f64)> {
    let primary = match app.primary_monitor() {
        Ok(Some(monitor)) => Screen::of(&monitor),
        Ok(None) => {
            report("incoming window placement", &"no primary monitor");
            return None;
        }
        Err(error) => {
            report("incoming window placement", &error);
            return None;
        }
    };
    let screens = match app.available_monitors() {
        Ok(monitors) => monitors.iter().map(Screen::of).collect(),
        Err(error) => {
            report("incoming window placement", &error);
            Vec::new()
        }
    };
    let cursor = match app.cursor_position() {
        Ok(cursor) => Some(cursor),
        Err(error) => {
            report("incoming window placement", &error);
            None
        }
    };
    Some(panel_position(
        cursor,
        &primary,
        &screens,
        INCOMING_WIDTH,
        INCOMING_MARGIN,
    ))
}

pub fn show_incoming<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    show_incoming_at(app, || incoming_placement(app))
}

fn show_incoming_at<R: Runtime>(
    app: &AppHandle<R>,
    place: impl FnOnce() -> Option<(f64, f64)>,
) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(INCOMING) {
        return window.show();
    }
    let config = incoming_config(place());
    guarded(
        WebviewWindowBuilder::from_config(app, &config)?,
        app,
        INCOMING,
    )
    .build()
    .map(|_| ())
}

pub fn hide_incoming<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    match app.get_webview_window(INCOMING) {
        Some(window) => window.destroy(),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
