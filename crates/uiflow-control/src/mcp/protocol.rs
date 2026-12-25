//! Minimal JSON-RPC 2.0 + MCP message types used by the stdio and Streamable
//! HTTP transports.

use serde_json::{json, Value};

pub const JSONRPC_VERSION: &str = "2.0";
/// Latest protocol version advertised by this server.
pub const LATEST_PROTOCOL_VERSION: &str = "2025-03-26";
/// Protocol versions accepted from clients during `initialize`.
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-03-26"];

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
pub const FORBIDDEN: i64 = -32001;
pub const RESOURCE_NOT_FOUND: i64 = -32002;

#[derive(Debug, Clone, PartialEq)]
pub struct JsonRpcRequest {
    /// `None` means the message is a notification.
    pub id: Option<Value>,
    pub method: String,
    pub params: Value,
}

impl JsonRpcRequest {
    pub fn is_notification(&self) -> bool {
        self.id.is_none()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(code: i64, message: impl Into<String>, data: Value) -> Self {
        Self {
            code,
            message: message.into(),
            data: Some(data),
        }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(INVALID_PARAMS, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(FORBIDDEN, message)
    }

    pub fn method_not_found(method: &str) -> Self {
        Self::new(METHOD_NOT_FOUND, format!("Method not found: {method}"))
    }

    pub fn to_json(&self) -> Value {
        let mut object = json!({
            "code": self.code,
            "message": self.message
        });
        if let Some(data) = &self.data {
            if let Some(map) = object.as_object_mut() {
                map.insert("data".to_string(), data.clone());
            }
        }
        object
    }
}

/// Parse a JSON-RPC request object. On failure returns the response id and error.
pub fn parse_request(value: &Value) -> Result<JsonRpcRequest, (Value, RpcError)> {
    let Some(object) = value.as_object() else {
        return Err((
            Value::Null,
            RpcError::new(INVALID_REQUEST, "request must be a JSON object"),
        ));
    };
    let id_present = object.contains_key("id");
    let id = object.get("id").cloned();
    let error_id = if id_present {
        id.clone().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some(JSONRPC_VERSION) {
        return Err((
            error_id,
            RpcError::new(INVALID_REQUEST, "jsonrpc must be \"2.0\""),
        ));
    }
    let Some(method) = object
        .get("method")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
    else {
        return Err((
            error_id,
            RpcError::new(INVALID_REQUEST, "method must be a non-empty string"),
        ));
    };
    let params = object.get("params").cloned().unwrap_or_else(|| json!({}));
    if !(params.is_object() || params.is_array() || params.is_null()) {
        return Err((
            error_id,
            RpcError::new(INVALID_PARAMS, "params must be an object or array"),
        ));
    }
    Ok(JsonRpcRequest {
        id: if id_present {
            Some(id.unwrap_or(Value::Null))
        } else {
            None
        },
        method: method.to_string(),
        params: if params.is_null() { json!({}) } else { params },
    })
}

pub fn success_response(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "result": result
    })
}

pub fn error_response(id: Value, error: &RpcError) -> Value {
    json!({
        "jsonrpc": JSONRPC_VERSION,
        "id": id,
        "error": error.to_json()
    })
}
