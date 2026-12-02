use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Runtime};

use crate::app_menu;
use crate::error::{ErrorCode, report};
use crate::windows;

const TRAY_ID: &str = "hail";
const ITEM_STATUS: &str = "status";
const ITEM_DND: &str = "dnd";
const ITEM_OPEN: &str = "open";
const ITEM_SETTINGS: &str = "settings";
const ITEM_QUIT: &str = "quit";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayState {
    Registered,
    Unregistered,
    Offline,
    Update,
}

impl TrayState {
    pub fn parse(value: &str) -> Option<TrayState> {
        match value {
            "registered" => Some(TrayState::Registered),
            "unregistered" => Some(TrayState::Unregistered),
            "offline" => Some(TrayState::Offline),
            "update" => Some(TrayState::Update),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TrayState::Registered => "Ready for calls",
            TrayState::Unregistered => "An account isn't registered",
            TrayState::Offline => "No network connection",
            TrayState::Update => "Update required",
        }
    }

    fn icon(self) -> Image<'static> {
        match self {
            TrayState::Registered => tauri::include_image!("icons/tray/registered.png"),
            TrayState::Unregistered => tauri::include_image!("icons/tray/unregistered.png"),
            TrayState::Offline => tauri::include_image!("icons/tray/offline.png"),
            TrayState::Update => tauri::include_image!("icons/tray/update.png"),
        }
    }
}

pub struct TrayItems<R: Runtime> {
    status: MenuItem<R>,
}

pub fn build<R: Runtime>(app: &AppHandle<R>, initial: TrayState) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, ITEM_STATUS, initial.label(), false, None::<&str>)?;
    let dnd = CheckMenuItem::with_id(app, ITEM_DND, "Do Not Disturb", false, false, None::<&str>)?;
    let open = MenuItem::with_id(app, ITEM_OPEN, "Open Hail", true, Some("CmdOrCtrl+0"))?;
    let settings = MenuItem::with_id(app, ITEM_SETTINGS, "Settings…", true, Some("CmdOrCtrl+,"))?;
    let quit = MenuItem::with_id(app, ITEM_QUIT, "Quit Hail", true, Some("CmdOrCtrl+Q"))?;
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &PredefinedMenuItem::separator(app)?,
            &dnd,
            &PredefinedMenuItem::separator(app)?,
            &open,
            &settings,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(initial.icon())
        .tooltip(initial.label())
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(on_menu_event)
        .build(app)?;
    app.manage(TrayItems { status });
    Ok(())
}

pub fn set_state<R: Runtime>(app: &AppHandle<R>, state: TrayState) -> Result<(), ErrorCode> {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        report("tray state", &"the tray icon is missing");
        return Err(ErrorCode::Failed);
    };
    let fail = |error: tauri::Error| {
        report("tray state", &error);
        ErrorCode::Failed
    };
    tray.set_icon_templated(Some(state.icon())).map_err(fail)?;
    tray.set_tooltip(Some(state.label())).map_err(fail)?;
    if let Some(items) = app.try_state::<TrayItems<R>>() {
        items.status.set_text(state.label()).map_err(fail)?;
    }
    Ok(())
}

fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    match event.id().as_ref() {
        ITEM_OPEN => windows::show_main(app),
        ITEM_SETTINGS => windows::open_settings(app),
        ITEM_QUIT => app.exit(0),
        ITEM_DND | ITEM_STATUS | app_menu::ITEM_QUIT => {}
        other => report("tray menu", &format_args!("unknown item {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registration_summary_maps_to_its_own_icon_shape() {
        let states = ["registered", "unregistered", "offline", "update"]
            .map(|name| TrayState::parse(name).unwrap());
        let icons: Vec<Vec<u8>> = states
            .iter()
            .map(|state| state.icon().rgba().to_vec())
            .collect();
        for (index, icon) in icons.iter().enumerate() {
            for other in &icons[index + 1..] {
                assert_ne!(icon, other);
            }
        }
    }

    #[test]
    fn tray_icons_are_one_colour_template_images() {
        for state in [
            TrayState::Registered,
            TrayState::Unregistered,
            TrayState::Offline,
            TrayState::Update,
        ] {
            let icon = state.icon();
            assert_eq!((icon.width(), icon.height()), (36, 36));
            for pixel in icon.rgba().as_chunks::<4>().0 {
                assert_eq!(&pixel[..3], &[0, 0, 0], "{state:?}");
            }
        }
    }

    #[test]
    fn unknown_tray_states_are_rejected() {
        for value in ["", "Registered", "online", "registered ", "update\0"] {
            assert_eq!(TrayState::parse(value), None, "{value:?}");
        }
    }
}
