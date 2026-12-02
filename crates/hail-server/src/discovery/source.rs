use std::error::Error;
use std::future::Future;
use std::pin::Pin;

#[derive(Debug, Clone, PartialEq)]
pub struct MethodRow {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub enabled: bool,
    pub position: i32,
    pub config: serde_json::Value,
}

#[derive(Debug, thiserror::Error)]
#[error("cannot list authentication methods: {0}")]
pub struct SourceError(#[source] Box<dyn Error + Send + Sync>);

impl SourceError {
    pub fn new(error: impl Into<Box<dyn Error + Send + Sync>>) -> SourceError {
        SourceError(error.into())
    }
}

pub type MethodRows<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<MethodRow>, SourceError>> + Send + 'a>>;

pub trait MethodSource: Send + Sync {
    fn list_enabled_ordered(&self) -> MethodRows<'_>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoMethods;

impl MethodSource for NoMethods {
    fn list_enabled_ordered(&self) -> MethodRows<'_> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
}

#[derive(Debug, Clone, Default)]
pub struct StaticMethods(Vec<MethodRow>);

impl StaticMethods {
    pub fn new(rows: Vec<MethodRow>) -> StaticMethods {
        StaticMethods(rows)
    }
}

impl MethodSource for StaticMethods {
    fn list_enabled_ordered(&self) -> MethodRows<'_> {
        let mut rows: Vec<MethodRow> = self.0.iter().filter(|row| row.enabled).cloned().collect();
        rows.sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));
        Box::pin(std::future::ready(Ok(rows)))
    }
}
