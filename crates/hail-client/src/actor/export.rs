use std::io;

use hail_core::diagnostics::{BundleInfo, Diagnostics, DiagnosticsError};
use serde_json::Value;

use super::{Actor, Reply, Work};
use crate::error::ErrorCode;
use crate::request::ExportTarget;
use crate::wire::ExportWire;

impl Actor {
    pub(super) fn export_diagnostics(&mut self, target: ExportTarget, reply: Reply) {
        let diagnostics = self.core.diagnostics();
        let handle = self
            .work
            .spawn(async move { Work::Answer(export(diagnostics, target).await) });
        self.pending.insert(handle.id(), reply);
    }
}

async fn export(diagnostics: Diagnostics, target: ExportTarget) -> Result<Value, ErrorCode> {
    let info = BundleInfo::new(target.app_version);
    let summary = diagnostics
        .export_bundle(&info, &target.path)
        .await
        .map_err(export_error)?;
    let wire = ExportWire::from_summary(&summary).ok_or_else(|| {
        tracing::error!("the diagnostics bundle was written without a file name");
        ErrorCode::Failed
    })?;
    serde_json::to_value(wire).map_err(|_| ErrorCode::Failed)
}

fn export_error(error: DiagnosticsError) -> ErrorCode {
    match &error {
        DiagnosticsError::InvalidDestination(reason) => {
            tracing::info!(reason, "the diagnostics export destination was refused");
            ErrorCode::InvalidArgument
        }
        DiagnosticsError::Io { source, .. } if source.kind() == io::ErrorKind::AlreadyExists => {
            tracing::info!("the diagnostics export destination already exists");
            ErrorCode::AlreadyExists
        }
        _ => {
            tracing::warn!(%error, "the diagnostics export failed");
            ErrorCode::Failed
        }
    }
}
