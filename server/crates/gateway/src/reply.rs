use a3_core::{NameError, Refusal, SpecError};
use a3_protocol::{ErrorCode, Failure};
use axum::{
    Json,
    extract::{multipart::MultipartError, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};

use crate::{Hitch, Trouble};

#[derive(Debug, thiserror::Error)]
pub(crate) enum Problem {
    #[error("最低插件版本必须是三段数字")]
    InvalidVersion,
    #[error("口令不对，或者登录过期了")]
    Unauthorized,
    #[error("没有这个项目的写入权限")]
    NotAllowed,
    #[error("只有项目的管理员能改")]
    AdminOnly,
    #[error("只有工厂的主人能改")]
    OwnerOnly,
    #[error("从工厂只能拉代码，不能推")]
    ReadOnly,
    #[error("等着接入的电脑太多了，过一会儿再试")]
    Crowded,
    #[error("这台电脑没有在等了。看看它的设置页还显示不显示这个短号")]
    Gone,
    #[error("没有这个 Skill")]
    NoSkill,
    #[error("工厂还没装好，打开网页接着装")]
    NotInstalled,
    #[error("要输入「{0}」两个字")]
    Unsure(&'static str),
    #[error("Server 正在停下")]
    Stopping,
    #[error("工厂正忙，请稍后重试")]
    Busy,
    #[error(transparent)]
    Name(#[from] NameError),
    #[error(transparent)]
    Spec(#[from] SpecError),
    #[error(transparent)]
    Body(#[from] JsonRejection),
    #[error("代码包没有收全：{0}")]
    Parcel(#[from] MultipartError),
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error(transparent)]
    Trouble(#[from] Trouble),
}

impl Problem {
    fn kind(&self) -> (StatusCode, ErrorCode) {
        match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized),
            Self::NotAllowed | Self::ReadOnly => (StatusCode::FORBIDDEN, ErrorCode::NotAllowed),
            Self::AdminOnly | Self::OwnerOnly => (StatusCode::FORBIDDEN, ErrorCode::AdminOnly),
            Self::Busy => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Full),
            Self::Crowded => (StatusCode::TOO_MANY_REQUESTS, ErrorCode::Full),
            Self::Gone => (StatusCode::NOT_FOUND, ErrorCode::UnknownMachine),
            Self::NoSkill => (StatusCode::NOT_FOUND, ErrorCode::BadPipeline),
            Self::NotInstalled => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::NotInstalled),
            Self::Unsure(_) => (StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
            Self::Trouble(Trouble::Hitch(hitch)) => match hitch {
                Hitch::NotEntered | Hitch::WrongInstallCode | Hitch::WrongDigits | Hitch::UsedDigits => {
                    (StatusCode::CONFLICT, ErrorCode::WrongCode)
                }
                Hitch::TooMany(_) => (StatusCode::TOO_MANY_REQUESTS, ErrorCode::Full),
                Hitch::Unfinished(_) => (StatusCode::CONFLICT, ErrorCode::Busy),
                Hitch::Fixed => (StatusCode::CONFLICT, ErrorCode::NoStore),
                Hitch::Unbound | Hitch::NothingEarlier | Hitch::NoRound(_) | Hitch::Setting(_) => {
                    (StatusCode::BAD_REQUEST, ErrorCode::BadSetting)
                }
            },
            Self::Stopping | Self::Trouble(Trouble::Store) => {
                (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Stopping)
            }
            Self::Body(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                (StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::TooLong)
            }
            Self::InvalidVersion | Self::Name(_) | Self::Spec(_) | Self::Body(_) => {
                (StatusCode::BAD_REQUEST, ErrorCode::BadRequest)
            }
            Self::Trouble(Trouble::NoStorage) => (StatusCode::CONFLICT, ErrorCode::NoStorage),
            Self::Trouble(Trouble::Storage(_)) => (StatusCode::BAD_GATEWAY, ErrorCode::StorageFailed),
            Self::Trouble(Trouble::NoWorkspace) => (StatusCode::CONFLICT, ErrorCode::NoWorkspace),
            Self::Trouble(Trouble::GitHub(_)) => (StatusCode::BAD_GATEWAY, ErrorCode::GithubFailed),
            Self::Trouble(Trouble::BadCode(_)) | Self::Parcel(_) => {
                (StatusCode::CONFLICT, ErrorCode::BadCode)
            }
            Self::Trouble(Trouble::NotPublic(_)) => (StatusCode::CONFLICT, ErrorCode::NotPublic),
            Self::Trouble(Trouble::NoStore) => (StatusCode::CONFLICT, ErrorCode::NoStore),
            Self::Trouble(Trouble::Away(_)) => (StatusCode::CONFLICT, ErrorCode::NoAnswer),
            Self::Trouble(Trouble::NoAnswer) => (StatusCode::GATEWAY_TIMEOUT, ErrorCode::NoAnswer),
            Self::Trouble(Trouble::BadPipeline(_)) => (StatusCode::BAD_REQUEST, ErrorCode::BadPipeline),
            Self::Trouble(Trouble::ProposalWaiting(_)) => (StatusCode::CONFLICT, ErrorCode::ProposalWaiting),
            Self::Trouble(Trouble::Stale(_)) => (StatusCode::CONFLICT, ErrorCode::Stale),
            Self::Trouble(Trouble::NoSuchRepo(_)) => (StatusCode::NOT_FOUND, ErrorCode::UnknownProject),
            Self::Trouble(Trouble::NoLogin) => (StatusCode::NOT_FOUND, ErrorCode::NoLogin),
            Self::Refused(refusal) | Self::Trouble(Trouble::Refused(refusal)) => match refusal {
                Refusal::UnknownMachine(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownMachine),
                Refusal::RepeatedMachine(_) => (StatusCode::CONFLICT, ErrorCode::RepeatedMachine),
                Refusal::UnknownRepo(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownProject),
                Refusal::RepeatedRepo(_) => (StatusCode::CONFLICT, ErrorCode::RepeatedProject),
                Refusal::WhichRepo => (StatusCode::BAD_REQUEST, ErrorCode::WhichProject),
                Refusal::StillOpen(..) | Refusal::StillWorking(..) => (StatusCode::CONFLICT, ErrorCode::Busy),
                Refusal::UnknownRun(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownRun),
                Refusal::RepeatedRun(_) => (StatusCode::CONFLICT, ErrorCode::RepeatedRun),
                Refusal::NotYours(_) => (StatusCode::FORBIDDEN, ErrorCode::NotYours),
                Refusal::NothingToContinue(_) => (StatusCode::CONFLICT, ErrorCode::NothingToContinue),
                Refusal::SessionElsewhere(_) => (StatusCode::CONFLICT, ErrorCode::SessionElsewhere),
                Refusal::AnswerTooLong => (StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::TooLong),
                Refusal::Full | Refusal::TooManyOrders => (StatusCode::INSUFFICIENT_STORAGE, ErrorCode::Full),
                Refusal::AlreadyFinished(_) => (StatusCode::CONFLICT, ErrorCode::AlreadyFinished),
                Refusal::RepeatedFile(_) | Refusal::BadSize(_) | Refusal::TooManyFiles => {
                    (StatusCode::BAD_REQUEST, ErrorCode::BadFile)
                }
                Refusal::UnknownFile(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownFile),
                Refusal::MissingFiles(_) => (StatusCode::CONFLICT, ErrorCode::MissingFiles),
                Refusal::NotIndependent
                | Refusal::NoCodeHere
                | Refusal::NoDescription
                | Refusal::BadTitle
                | Refusal::Unlinked(_)
                | Refusal::NotDelivered
                | Refusal::NothingToDeliver
                | Refusal::BadNote
                | Refusal::BadChecks
                | Refusal::NotByMain
                | Refusal::NobodyToAsk
                | Refusal::StillAsking
                | Refusal::Unanswered
                | Refusal::Unheard(_)
                | Refusal::OnlyByMain => (StatusCode::CONFLICT, ErrorCode::NotReady),
                Refusal::NoConfig => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::BadConfig),
                Refusal::BadConfig(_) => (StatusCode::CONFLICT, ErrorCode::BadConfig),
                Refusal::NotNow(_) => (StatusCode::CONFLICT, ErrorCode::NotNow),
                Refusal::ReviewChanged | Refusal::SessionsChanged => (StatusCode::CONFLICT, ErrorCode::Stale),
                Refusal::BadReview
                | Refusal::BadText
                | Refusal::PlainMachine(_)
                | Refusal::BadTuning
                | Refusal::BadModel
                | Refusal::UnknownPipeline(_)
                | Refusal::NoSuchStep(_)
                | Refusal::NoReason
                | Refusal::NoAnswer
                | Refusal::NothingSaid
                | Refusal::NoForeman
                | Refusal::BadQuestion => (StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
                Refusal::UnknownOrder(_) => (StatusCode::NOT_FOUND, ErrorCode::UnknownOrder),
                Refusal::RepeatedOrder(_) => (StatusCode::CONFLICT, ErrorCode::RepeatedOrder),
            },
        }
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let (status, code) = self.kind();
        let mut response = (status, Json(Failure { code, message: self.to_string() })).into_response();
        if matches!(self, Self::Busy) {
            response
                .headers_mut()
                .insert(axum::http::header::RETRY_AFTER, axum::http::HeaderValue::from_static("1"));
        }
        response
    }
}
