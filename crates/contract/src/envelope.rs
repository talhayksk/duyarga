//! Transport-independent envelope (architecture §5.1):
//!
//! ```json
//! // request
//! { "id": "<uuid v4>", "method": "<area>.<action>", "params": { } }
//! // success
//! { "id": "<uuid v4>", "result": { } }
//! // failure
//! { "id": "<uuid v4>", "error": { "code": "…", "message": "…", "details": { } } }
//! ```

use crate::error::ApiError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Request {
    pub id: String,
    pub method: String,
    #[serde(default)]
    #[ts(type = "Record<string, unknown>")]
    pub params: Value,
}

impl Request {
    pub fn new(id: impl Into<String>, method: impl Into<String>, params: Value) -> Self {
        Self {
            id: id.into(),
            method: method.into(),
            params,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(untagged)]
pub enum Response {
    Success {
        id: String,
        #[ts(type = "unknown")]
        result: Value,
    },
    Failure {
        id: String,
        error: ApiError,
    },
}

impl Response {
    pub fn ok(id: impl Into<String>, result: impl Serialize) -> Self {
        let value = serde_json::to_value(result).unwrap_or(Value::Null);
        Response::Success {
            id: id.into(),
            result: value,
        }
    }

    pub fn err(id: impl Into<String>, error: ApiError) -> Self {
        Response::Failure {
            id: id.into(),
            error,
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Response::Success { id, .. } | Response::Failure { id, .. } => id,
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, Response::Success { .. })
    }

    pub fn error(&self) -> Option<&ApiError> {
        match self {
            Response::Failure { error, .. } => Some(error),
            _ => None,
        }
    }

    pub fn result(&self) -> Option<&Value> {
        match self {
            Response::Success { result, .. } => Some(result),
            _ => None,
        }
    }
}
