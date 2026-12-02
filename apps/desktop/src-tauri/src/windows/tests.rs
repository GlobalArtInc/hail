use std::sync::{Arc, Mutex};

use tauri::test::MockRuntime;
use tauri::{Manager, RunEvent};

use super::*;
use crate::test_support::run_mock_app;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> LogicalRect {
    LogicalRect {
        x,
        y,
        width,
        height,
    }
}

fn screen(bounds: LogicalRect, menu_bar: f64, scale: f64) -> Screen {
    Screen {
        bounds,
        work_area: rect(
            bounds.x,
            bounds.y + menu_bar,
            bounds.width,
            bounds.height - menu_bar,
        ),
        scale,
    }
}

fn place(cursor: Option<(f64, f64)>, primary: &Screen, screens: &[Screen]) -> (f64, f64) {
    let cursor = cursor.map(|(x, y)| PhysicalPosition::new(x, y));
    panel_position(cursor, primary, screens, INCOMING_WIDTH, INCOMING_MARGIN)
}

#[test]
fn only_the_bundled_app_origin_may_be_navigated_to() {
    for allowed in [
        "tauri://localhost",
        "tauri://localhost/index.html#/incoming",
        "tauri://LOCALHOST/index.html",
    ] {
        assert!(navigation_allowed(&url(allowed), None), "{allowed}");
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
        assert!(!navigation_allowed(&url(denied), None), "{denied}");
    }
}

#[test]
fn the_dev_server_is_allowed_only_in_dev_and_only_on_its_port() {
    let dev = url("http://localhost:1420");
    let page = url("http://localhost:1420/index.html#/keypad");
    assert_eq!(active_dev_url(false, Some(&dev)), None);
    assert!(!navigation_allowed(
        &page,
        active_dev_url(false, Some(&dev)).as_ref()
    ));

    let active = active_dev_url(true, Some(&dev));
    assert!(navigation_allowed(&page, active.as_ref()));
    assert!(navigation_allowed(
        &url("tauri://localhost/"),
        active.as_ref()
    ));
    for denied in [
        "http://localhost:1421/",
        "https://localhost:1420/",
        "http://127.0.0.1:1420/",
        "http://localhost.example.com:1420/",
    ] {
        assert!(
            !navigation_allowed(&url(denied), active.as_ref()),
            "{denied}"
        );
    }
}

#[test]
fn new_windows_are_always_denied() {
    assert!(matches!(
        new_window_response::<MockRuntime>(),
        NewWindowResponse::Deny
    ));
}

#[test]
fn the_panel_uses_the_primary_screen_when_there_is_only_one() {
    let primary = screen(rect(0.0, 0.0, 1512.0, 982.0), 25.0, 2.0);
    assert_eq!(
        place(Some((2000.0, 1000.0)), &primary, &[primary]),
        (1096.0, 41.0)
    );
    let narrow = screen(rect(100.0, 0.0, 300.0, 400.0), 0.0, 1.0);
    assert_eq!(place(None, &narrow, &[narrow]).0, 100.0);
}

#[test]
fn the_panel_follows_the_cursor_across_screens_with_different_scales() {
    let primary = screen(rect(0.0, 0.0, 1512.0, 982.0), 25.0, 2.0);
    let external = screen(rect(1512.0, 0.0, 1920.0, 1080.0), 0.0, 1.0);
    let screens = [primary, external];
    assert_eq!(
        place(Some((4000.0, 1000.0)), &primary, &screens),
        (3016.0, 16.0)
    );
    assert_eq!(
        place(Some((2000.0, 1000.0)), &primary, &screens),
        (1096.0, 41.0)
    );
}

#[test]
fn the_panel_reaches_a_screen_left_of_the_primary_one() {
    let primary = screen(rect(0.0, 0.0, 1512.0, 982.0), 25.0, 2.0);
    let left = screen(rect(-1920.0, 0.0, 1920.0, 1080.0), 0.0, 1.0);
    assert_eq!(
        place(Some((-1000.0, 600.0)), &primary, &[primary, left]),
        (-416.0, 16.0)
    );
}

#[test]
fn a_cursor_outside_every_screen_falls_back_to_the_primary_one() {
    let primary = screen(rect(0.0, 0.0, 1512.0, 982.0), 25.0, 2.0);
    let external = screen(rect(1512.0, 0.0, 1920.0, 1080.0), 0.0, 1.0);
    let screens = [external, primary];
    assert_eq!(
        place(Some((100_000.0, 100_000.0)), &primary, &screens),
        (1096.0, 41.0)
    );
    assert_eq!(place(None, &primary, &screens), (1096.0, 41.0));
}

#[test]
fn the_incoming_panel_never_takes_focus_and_floats_above_other_windows() {
    let config = incoming_config(Some((3016.0, 16.0)));
    assert_eq!(config.label, INCOMING);
    assert!(!config.focus);
    assert!(config.always_on_top && config.visible_on_all_workspaces);
    assert!(config.accept_first_mouse && config.skip_taskbar);
    assert!(!config.decorations && !config.resizable);
    assert_eq!(
        (config.x, config.y, config.center),
        (Some(3016.0), Some(16.0), false)
    );
    assert_eq!(
        (config.width, config.height),
        (INCOMING_WIDTH, INCOMING_HEIGHT)
    );

    let centred = incoming_config(None);
    assert_eq!((centred.x, centred.y, centred.center), (None, None, true));
}

#[test]
fn the_incoming_panel_is_reused_while_shown_and_destroyed_on_hide() {
    let counts = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&counts);
    run_mock_app(move |app, event| {
        if matches!(event, RunEvent::Ready) {
            for _ in 0..2 {
                show_incoming_at(app, || Some((10.0, 20.0))).expect("show incoming");
                seen.lock().unwrap().push(app.webview_windows().len());
            }
            hide_incoming(app).expect("hide incoming");
        }
    })
    .expect("destroying the only window ends the mock app");
    assert_eq!(*counts.lock().unwrap(), vec![1, 1]);
}
