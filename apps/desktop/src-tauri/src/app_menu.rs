use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Runtime};

pub const ITEM_QUIT: &str = "app-quit";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuAction {
    Quit,
}

fn action(id: &str) -> Option<MenuAction> {
    match id {
        ITEM_QUIT => Some(MenuAction::Quit),
        _ => None,
    }
}

pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let quit = MenuItem::with_id(app, ITEM_QUIT, "Quit Hail", true, Some("CmdOrCtrl+Q"))?;
    let hail = Submenu::with_items(
        app,
        "Hail",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("About Hail"), None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, Some("Hide Hail"))?,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, Some("Undo"))?,
            &PredefinedMenuItem::redo(app, Some("Redo"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, Some("Cut"))?,
            &PredefinedMenuItem::copy(app, Some("Copy"))?,
            &PredefinedMenuItem::paste(app, Some("Paste"))?,
            &PredefinedMenuItem::select_all(app, Some("Select All"))?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some("Minimize"))?,
            &PredefinedMenuItem::maximize(app, Some("Zoom"))?,
        ],
    )?;
    Menu::with_items(app, &[&hail, &edit, &window])
}

pub fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    if action(event.id().as_ref()) == Some(MenuAction::Quit) {
        app.exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_quit_item_quits_through_the_app_exit_path() {
        assert_eq!(action(ITEM_QUIT), Some(MenuAction::Quit));
        for other in ["quit", "open", "settings", "dnd", "status", ""] {
            assert_eq!(action(other), None, "{other:?}");
        }
    }
}
