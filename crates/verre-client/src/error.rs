use thiserror::Error;
use verre_proto::rpc::ErrorCode;

#[derive(Debug, Clone, Error)]
pub enum ClientError {
    #[error("invalid server URL: {0}")]
    InvalidUrl(String),

    #[error("authentication required: {0}")]
    Unauthorized(String),

    #[error("too many requests: {0}")]
    RateLimited(String),

    #[error("HTTP {status}: {message}")]
    Http { status: u16, message: String },

    #[error("network error: {0}")]
    Network(String),

    #[error("request timed out")]
    Timeout,

    #[error("connection lost")]
    Disconnected,

    #[error("protocol error: {0}")]
    Protocol(String),

    #[error("delivery could not be confirmed: {0}")]
    DeliveryUnknown(String),

    #[error("background work is still running: {0}")]
    BackgroundWork(String),

    #[error("request cancelled: {0}")]
    Cancelled(String),

    #[error("RPC error ({code:?}): {message}")]
    Rpc { code: ErrorCode, message: String },
}

impl ClientError {
    pub fn from_rpc(code: ErrorCode, message: String) -> Self {
        match code {
            ErrorCode::Unauthorized => Self::Unauthorized(message),
            ErrorCode::DeliveryUnknown => Self::DeliveryUnknown(message),
            ErrorCode::BackgroundWork => Self::BackgroundWork(message),
            ErrorCode::Cancelled => Self::Cancelled(message),
            other => Self::Rpc {
                code: other,
                message,
            },
        }
    }

    pub fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Unauthorized(_))
    }
}

pub type Result<T> = std::result::Result<T, ClientError>;
