//! Errors a request can end with, as `src/server/errors.ts`.

use srs_store::StoreError;

/// An error answered as a JSON:API error document.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub title: &'static str,
    pub detail: String,
    pub parameter: Option<String>,
}

macro_rules! factory {
    ($name:ident, $status:expr, $title:expr) => {
        pub fn $name(detail: impl Into<String>) -> ApiError {
            ApiError {
                status: $status,
                title: $title,
                detail: detail.into(),
                parameter: None,
            }
        }
    };
    ($name:ident, $with:ident, $status:expr, $title:expr) => {
        factory!($name, $status, $title);
        pub fn $with(detail: impl Into<String>, parameter: impl Into<String>) -> ApiError {
            ApiError {
                status: $status,
                title: $title,
                detail: detail.into(),
                parameter: Some(parameter.into()),
            }
        }
    };
}

factory!(bad_request, bad_request_at, 400, "Bad Request");
factory!(unauthorized, 401, "Unauthorized");
factory!(forbidden, forbidden_at, 403, "Forbidden");
factory!(not_found, 404, "Not Found");
factory!(method_not_allowed, 405, "Method Not Allowed");
factory!(not_acceptable, 406, "Not Acceptable");
factory!(conflict, 409, "Conflict");
factory!(unsupported_media_type, 415, "Unsupported Media Type");
factory!(too_many_requests, 429, "Too Many Requests");

/// An unexpected failure: logged, and answered as a plain 500.
pub fn internal(message: impl std::fmt::Display) -> ApiError {
    eprintln!("{message}");
    ApiError {
        status: 500,
        title: "Internal Server Error",
        detail: "Internal server error".into(),
        parameter: None,
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        internal(error.message)
    }
}

/// What a request handler gives back.
pub type ApiResult<T> = Result<T, ApiError>;
