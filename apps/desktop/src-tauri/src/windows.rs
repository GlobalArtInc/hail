use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Runtime, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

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

pub fn app_origin_allowed(url: &Url, dev_origin: Option<&Url>) -> bool {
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
        || dev_origin.is_some_and(|dev| {
            dev.host_str()
                .is_some_and(|host| same(dev.scheme(), host, dev.port_or_known_default()))
        })
}

pub fn incoming_position(work_area: LogicalRect) -> (f64, f64) {
    let x = work_area.x + work_area.width - INCOMING_WIDTH - INCOMING_MARGIN;
    let y = work_area.y + INCOMING_MARGIN;
    (x.max(work_area.x), y)
}

fn dev_origin<R: Runtime>(app: &AppHandle<R>) -> Option<Url> {
    if tauri::is_dev() {
        app.config().build.dev_url.clone()
    } else {
        None
    }
}

fn guarded<'a, R: Runtime>(
    builder: WebviewWindowBuilder<'a, R, AppHandle<R>>,
    app: &AppHandle<R>,
    label: &'static str,
) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
    let origin = dev_origin(app);
    builder
        .devtools(cfg!(debug_assertions))
        .on_navigation(move |url| {
            let allowed = app_origin_allowed(url, origin.as_ref());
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
            NewWindowResponse::Deny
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

fn pointer_work_area<R: Runtime>(app: &AppHandle<R>) -> Option<LogicalRect> {
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|cursor| app.monitor_from_point(cursor.x, cursor.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    Some(LogicalRect {
        x: f64::from(area.position.x) / scale,
        y: f64::from(area.position.y) / scale,
        width: f64::from(area.size.width) / scale,
        height: f64::from(area.size.height) / scale,
    })
}

pub fn show_incoming<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(INCOMING) {
        return window.show();
    }
    let builder = WebviewWindowBuilder::new(app, INCOMING, WebviewUrl::App(INCOMING_ROUTE.into()))
        .title(INCOMING_TITLE)
        .inner_size(INCOMING_WIDTH, INCOMING_HEIGHT)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .decorations(false)
        .shadow(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .focused(false)
        .accept_first_mouse(true);
    let builder = match pointer_work_area(app) {
        Some(area) => {
            let (x, y) = incoming_position(area);
            builder.position(x, y)
        }
        None => builder.center(),
    };
    guarded(builder, app, INCOMING).build().map(|_| ())
}

pub fn hide_incoming<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    match app.get_webview_window(INCOMING) {
        Some(window) => window.destroy(),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn only_the_bundled_app_origin_is_allowed_in_release() {
        for allowed in [
            "tauri://localhost",
            "tauri://localhost/index.html#/incoming",
            "tauri://LOCALHOST/index.html",
        ] {
            assert!(app_origin_allowed(&url(allowed), None), "{allowed}");
        }
        for denied in [
            "http://localhost:1420/",
            "https://example.com/",
            "http://tauri.localhost/",
            "tauri://example.com/",
            "tauri://user:secret@localhost/",
            "file:///etc/passwd",
            "data:text/html,hi",
            "javascript:alert(1)",
            "about:blank",
        ] {
            assert!(!app_origin_allowed(&url(denied), None), "{denied}");
        }
    }

    #[test]
    fn the_dev_server_is_allowed_only_when_configured_and_only_on_its_port() {
        let dev = url("http://localhost:1420");
        assert!(app_origin_allowed(
            &url("http://localhost:1420/index.html#/keypad"),
            Some(&dev)
        ));
        assert!(app_origin_allowed(&url("tauri://localhost/"), Some(&dev)));
        for denied in [
            "http://localhost:1421/",
            "https://localhost:1420/",
            "http://127.0.0.1:1420/",
            "http://localhost.example.com:1420/",
        ] {
            assert!(!app_origin_allowed(&url(denied), Some(&dev)), "{denied}");
        }
    }

    #[test]
    fn the_incoming_panel_sits_at_the_top_right_of_the_work_area() {
        let area = LogicalRect {
            x: 0.0,
            y: 25.0,
            width: 1512.0,
            height: 957.0,
        };
        assert_eq!(incoming_position(area), (1096.0, 41.0));

        let secondary = LogicalRect {
            x: -1920.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        };
        assert_eq!(incoming_position(secondary), (-416.0, 16.0));

        let narrow = LogicalRect {
            x: 100.0,
            y: 0.0,
            width: 300.0,
            height: 400.0,
        };
        assert_eq!(incoming_position(narrow).0, 100.0);
    }
}
