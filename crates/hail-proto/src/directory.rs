use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::FormBody;

pub const MAX_QUERY_CHARS: usize = 64;
pub const FUZZY_MIN_CHARS: usize = 3;
pub const DEFAULT_LIMIT: u32 = 20;
pub const MAX_LIMIT: u32 = 50;

impl FormBody for DirectoryQuery {}

#[derive(
    Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, ToSchema, IntoParams,
)]
#[into_params(parameter_in = Query)]
pub struct DirectoryQuery {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::auth::non_empty"
    )]
    #[schemars(with = "String", length(max = 64))]
    #[schema(value_type = String, required = false, max_length = 64)]
    #[param(value_type = String, required = false, max_length = 64)]
    pub q: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u32", range(min = 1, max = 50))]
    #[schema(value_type = u32, required = false, minimum = 1, maximum = 50)]
    #[param(value_type = u32, required = false, minimum = 1, maximum = 50)]
    pub limit: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::auth::non_empty"
    )]
    #[schemars(with = "String")]
    #[schema(value_type = String, required = false)]
    #[param(value_type = String, required = false)]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct DirectoryEntry {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub department: Option<String>,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ToSchema)]
pub struct DirectoryPage {
    pub entries: Vec<DirectoryEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}
