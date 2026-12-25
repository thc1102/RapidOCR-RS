//! Newline-delimited JSON protocol for the OCR sidecar.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{error::Error, types::RecognizeOptions};

pub const PROTOCOL_VERSION: u32 = 1;

/// One request line. Unknown fields are rejected to catch typos early.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Health {
        #[serde(default)]
        id: Option<Value>,
    },
    Ocr {
        #[serde(default)]
        id: Option<Value>,
        #[serde(alias = "image")]
        image_base64: String,
        #[serde(default)]
        options: RecognizeOptions,
    },
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Response {
    pub id: Value,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

impl Response {
    pub fn success(id: Option<Value>, result: Value) -> Self {
        Self {
            id: id.unwrap_or(Value::Null),
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn from_error(id: Option<Value>, error: &Error) -> Self {
        Self {
            id: id.unwrap_or(Value::Null),
            ok: false,
            result: None,
            error: Some(ErrorBody {
                code: error.code().to_string(),
                message: error.to_string(),
                retryable: error.retryable(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ErrorBody, Request, Response};
    use crate::error::Error;
    use serde_json::json;

    #[test]
    fn parses_health_request() {
        let request: Request = serde_json::from_str(r#"{"op":"health","id":7}"#).unwrap();
        assert!(matches!(request, Request::Health { .. }));
    }

    #[test]
    fn parses_ocr_request_with_options() {
        let request: Request = serde_json::from_str(
            r#"{"op":"ocr","id":"a","image_base64":"AAAA","options":{"text_score":0.7,"use_cls":false}}"#,
        )
        .unwrap();
        match request {
            Request::Ocr {
                image_base64,
                options,
                ..
            } => {
                assert_eq!(image_base64, "AAAA");
                assert_eq!(options.text_score, Some(0.7));
                assert_eq!(options.use_cls, Some(false));
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn rejects_unknown_fields() {
        let error =
            serde_json::from_str::<Request>(r#"{"op":"health","surprise":true}"#).unwrap_err();
        assert!(error.to_string().contains("unknown field"));
    }

    #[test]
    fn response_roundtrip_shape() {
        let response = Response {
            id: json!("req-1"),
            ok: true,
            result: Some(json!({"lines":[]})),
            error: None,
        };
        let text = serde_json::to_string(&response).unwrap();
        assert!(text.contains(r#""ok":true"#));
        assert!(!text.contains("error"));
    }

    #[test]
    fn maps_error_codes() {
        let response = Response::from_error(None, &Error::Image("bad".to_string()));
        let body: &ErrorBody = response.error.as_ref().unwrap();
        assert_eq!(body.code, "invalid_image");
        assert!(!body.retryable);
    }
}
