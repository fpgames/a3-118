use a3_core::{NameError, Refusal, SpecError};
use a3_protocol::{ErrorCode, Failure};
use axum::{
    Json,
    extract::rejection::JsonRejection,
    http::StatusCode,
    response::{IntoResponse, Response},
};

use crate::Trouble;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Problem {
    #[error("口令不对，或者登录过期了")]
    Unauthorized,
    #[error("没有这个仓库的写入权限")]
    NotAllowed,
    #[error("Server 正在停下")]
    Stopping,
    #[error(transparent)]
    Name(#[from] NameError),
    #[error(transparent)]
    Spec(#[from] SpecError),
    #[error(transparent)]
    Body(#[from] JsonRejection),
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error(transparent)]
    Trouble(#[from] Trouble),
}

impl Problem {
    fn kind(&self) -> (StatusCode, ErrorCode) {
        match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized),
            Self::NotAllowed => (StatusCode::FORBIDDEN, ErrorCode::NotAllowed),
            Self::Stopping | Self::Trouble(Trouble::Store) => {
                (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Stopping)
            }
            Self::Body(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                (StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::TooLong)
            }
            Self::Name(_) | Self::Spec(_) | Self::Body(_) => (StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
            Self::Trouble(Trouble::NoStorage) => (StatusCode::CONFLICT, ErrorCode::NoStorage),
            Self::Trouble(Trouble::Storage(_)) => (StatusCode::BAD_GATEWAY, ErrorCode::StorageFailed),
            Self::Trouble(Trouble::NoWorkspace) => (StatusCode::CONFLICT, ErrorCode::NoWorkspace),
            Self::Trouble(Trouble::GitHub(_)) => (StatusCode::BAD_GATEWAY, ErrorCode::GithubFailed),
            Self::Trouble(Trouble::NotPublic(_)) => (StatusCode::CONFLICT, ErrorCode::NotPublic),
            Self::Trouble(Trouble::NoLogin) => (StatusCode::NOT_FOUND, ErrorCode::NoLogin),
            Self::Refused(refusal) | Self::Trouble(Trouble::Refused(refusal)) => match refusal {
                Refusal::UnknownMachine(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownMachine),
                Refusal::UnknownRun(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownRun),
                Refusal::RepeatedRun(_) => (StatusCode::CONFLICT, ErrorCode::RepeatedRun),
                Refusal::NotYours(_) => (StatusCode::FORBIDDEN, ErrorCode::NotYours),
                Refusal::NothingToContinue(_) => (StatusCode::CONFLICT, ErrorCode::NothingToContinue),
                Refusal::SessionElsewhere(_) => (StatusCode::CONFLICT, ErrorCode::SessionElsewhere),
                Refusal::BadText => (StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
                Refusal::AnswerTooLong => (StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::TooLong),
                Refusal::Full | Refusal::TooManyOrders => (StatusCode::INSUFFICIENT_STORAGE, ErrorCode::Full),
                Refusal::AlreadyFinished(_) => (StatusCode::CONFLICT, ErrorCode::AlreadyFinished),
                Refusal::RepeatedFile(_) | Refusal::BadSize(_) | Refusal::TooManyFiles => {
                    (StatusCode::BAD_REQUEST, ErrorCode::BadFile)
                }
                Refusal::UnknownFile(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownFile),
                Refusal::MissingFiles(_) => (StatusCode::CONFLICT, ErrorCode::MissingFiles),
                Refusal::NoDescription
                | Refusal::NotDelivered
                | Refusal::NothingToDeliver
                | Refusal::BadNote
                | Refusal::BadChecks
                | Refusal::NotByMain
                | Refusal::OnlyByMain => (StatusCode::CONFLICT, ErrorCode::NotReady),
                Refusal::NoConfig => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::BadConfig),
                Refusal::BadConfig(_) => (StatusCode::CONFLICT, ErrorCode::BadConfig),
                Refusal::NotNow(_) => (StatusCode::CONFLICT, ErrorCode::NotNow),
                Refusal::UnknownPipeline(_) | Refusal::NoSuchStep(_) | Refusal::NoReason => {
                    (StatusCode::BAD_REQUEST, ErrorCode::BadRequest)
                }
                Refusal::UnknownOrder(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownOrder),
                Refusal::RepeatedOrder(_) => (StatusCode::CONFLICT, ErrorCode::RepeatedOrder),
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
