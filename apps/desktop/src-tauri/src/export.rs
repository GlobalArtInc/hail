use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use hail_client::{ExportTarget, Request};
use serde_json::Value;
use tauri::ipc::{InvokeBody, Request as Invocation};
use tauri::{AppHandle, Manager, Runtime, State, Webview};
use tauri_plugin_dialog::{Dialog, DialogExt};

use crate::bridge::Bridge;
use crate::commands::{SharedBridge, guarded, require};
use crate::error::{ErrorCode, report};
use crate::launch::VERSION;
use crate::limits;
use crate::requests::{self, Route};
use crate::windows::MAIN;

const ROUTE: Route = Route {
    command: "diagnostics_export",
    windows: &[MAIN],
    check: limits::none,
};
const FILTER_NAME: &str = "Hail diagnostics";
const EXTENSION: &str = "tar";
const SECONDS_PER_DAY: u64 = 86_400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    Chosen(PathBuf),
    Closed,
    Unusable,
}

pub trait SavePicker: Send + Sync + 'static {
    fn pick(&self, default_name: &str) -> Picked;
}

pub struct DialogPicker<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> DialogPicker<R> {
    pub fn new(app: AppHandle<R>) -> DialogPicker<R> {
        DialogPicker { app }
    }
}

impl<R: Runtime> SavePicker for DialogPicker<R> {
    fn pick(&self, default_name: &str) -> Picked {
        if self.app.try_state::<Dialog<R>>().is_none() {
            report("diagnostics export", &"the dialog plugin is not registered");
            return Picked::Unusable;
        }
        let mut dialog = self
            .app
            .dialog()
            .file()
            .set_file_name(default_name)
            .add_filter(FILTER_NAME, &[EXTENSION]);
        if let Some(main) = self.app.get_webview_window(MAIN) {
            dialog = dialog.set_parent(&main);
        }
        match dialog.blocking_save_file() {
            None => Picked::Closed,
            Some(chosen) => chosen.into_path().map_or(Picked::Unusable, Picked::Chosen),
        }
    }
}

pub struct Exporter {
    picker: Arc<dyn SavePicker>,
    running: AtomicBool,
}

pub type SharedExporter = Arc<Exporter>;

struct Claim<'a>(&'a AtomicBool);

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Exporter {
    pub fn new(picker: Arc<dyn SavePicker>) -> Exporter {
        Exporter {
            picker,
            running: AtomicBool::new(false),
        }
    }

    pub async fn export(&self, bridge: &Bridge, now: SystemTime) -> Result<Value, ErrorCode> {
        let _claim = self.claim()?;
        bridge.ready()?;
        let picker = Arc::clone(&self.picker);
        let name = bundle_name(now);
        let picked = tauri::async_runtime::spawn_blocking(move || picker.pick(&name))
            .await
            .map_err(|error| {
                report("diagnostics save dialog", &error);
                ErrorCode::Failed
            })?;
        let path = match picked {
            Picked::Chosen(path) => path,
            Picked::Closed => return Err(ErrorCode::Cancelled),
            Picked::Unusable => {
                report(
                    "diagnostics save dialog",
                    &"the dialog did not return a file path",
                );
                return Err(ErrorCode::Failed);
            }
        };
        bridge
            .execute(Request::DiagnosticsExportTo(ExportTarget::new(
                path, VERSION,
            )))
            .await
    }

    fn claim(&self) -> Result<Claim<'_>, ErrorCode> {
        self.running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Claim(&self.running))
            .map_err(|_| ErrorCode::Busy)
    }
}

fn civil_date(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

pub fn bundle_name(now: SystemTime) -> String {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (year, month, day) = civil_date(seconds / SECONDS_PER_DAY);
    let time = seconds % SECONDS_PER_DAY;
    format!(
        "hail-diagnostics-{year:04}{month:02}{day:02}-{:02}{:02}{:02}.{EXTENSION}",
        time / 3_600,
        time % 3_600 / 60,
        time % 60
    )
}

#[tauri::command]
pub async fn diagnostics_export<R: Runtime>(
    webview: Webview<R>,
    bridge: State<'_, SharedBridge>,
    exporter: State<'_, SharedExporter>,
    invocation: Invocation<'_>,
) -> Result<Value, ErrorCode> {
    require(&webview, ROUTE.windows)?;
    let InvokeBody::Json(args) = invocation.body() else {
        return Err(ErrorCode::InvalidArgument);
    };
    let Request::DiagnosticsExport = requests::parse(&ROUTE, args)? else {
        return Err(ErrorCode::InvalidArgument);
    };
    let bridge = Arc::clone(&bridge);
    let exporter = Arc::clone(&exporter);
    guarded(async move { exporter.export(&bridge, SystemTime::now()).await }).await
}

#[cfg(test)]
mod tests;
