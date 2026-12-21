// Generated from contracts/openapi/v1.json.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommandResult {
    pub operation: String,
    pub version: i64,
    pub cursor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemRemedy {
    SignIn,
    CheckAccess,
    Refresh,
    Resnapshot,
    Review,
    Wait,
    Reconnect,
    CheckActivity,
    Stop,
    ReduceSize,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemCode {
    InvalidRequest,
    Unauthenticated,
    Denied,
    Concealed,
    Expired,
    Stale,
    Conflict,
    Invalid,
    Unavailable,
    Throttled,
    Indeterminate,
    ChangedContext,
    TooLarge,
    MissingVersion,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Problem {
    pub r#type: String,
    pub title: String,
    pub status: i64,
    pub trace_id: String,
    pub retryable: bool,
    pub remedy: ProblemRemedy,
    pub code: ProblemCode,
}
