use a3_core::{NameError, Refusal};
use a3_protocol::{ErrorCode, Failure};
use axum::{
    Json,
    extract::rejection::JsonRejection,
    http::StatusCode,
    response::{IntoResponse, Response},
};

#[derive(Debug, thiserror::Error)]
pub(crate) enum Problem {
    #[error("口令不对")]
    Unauthorized,
    #[error("Server 正在停下")]
    Stopping,
    #[error(transparent)]
    Name(#[from] NameError),
    #[error(transparent)]
    Body(#[from] JsonRejection),
    #[error(transparent)]
    Refused(#[from] Refusal),
}

impl Problem {
    fn kind(&self) -> (StatusCode, ErrorCode) {
        match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized),
            Self::Stopping => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Stopping),
            Self::Body(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                (StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::TooLong)
            }
            Self::Name(_) | Self::Body(_) => (StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
            Self::Refused(refusal) => match refusal {
                Refusal::UnknownMachine(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownMachine),
                Refusal::UnknownRun(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownRun),
                Refusal::RepeatedRun(_) => (StatusCode::CONFLICT, ErrorCode::RepeatedRun),
                Refusal::NotYours(_) => (StatusCode::FORBIDDEN, ErrorCode::NotYours),
                Refusal::NothingToContinue(_) => (StatusCode::CONFLICT, ErrorCode::NothingToContinue),
                Refusal::SessionElsewhere(_) => (StatusCode::CONFLICT, ErrorCode::SessionElsewhere),
                Refusal::BadText => (StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
                Refusal::AnswerTooLong => (StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::TooLong),
                Refusal::Full => (StatusCode::INSUFFICIENT_STORAGE, ErrorCode::Full),
            },
        }
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let (status, code) = self.kind();
        (status, Json(Failure { code, message: self.to_string() })).into_response()
    }
}
