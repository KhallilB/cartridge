use std::fmt;

pub const ERR_APP_OFFLINE: i32 = -32010;
pub const ERR_AUTH_FAILED: i32 = -32011;
pub const ERR_MANIFEST_INVALID: i32 = -32012;
pub const ERR_PAYLOAD_TOO_LARGE: i32 = -32013;
pub const ERR_UPSTREAM_ERROR: i32 = -32014;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShimError {
    ManifestMissing(String),
    ManifestInvalid(String),
    AppOffline(String),
    AuthFailed,
    PayloadTooLarge(String),
    UpstreamError(String),
}

impl ShimError {
    pub fn rpc_code(&self) -> i32 {
        match self {
            Self::ManifestMissing(_) | Self::AppOffline(_) => ERR_APP_OFFLINE,
            Self::AuthFailed => ERR_AUTH_FAILED,
            Self::ManifestInvalid(_) => ERR_MANIFEST_INVALID,
            Self::PayloadTooLarge(_) => ERR_PAYLOAD_TOO_LARGE,
            Self::UpstreamError(_) => ERR_UPSTREAM_ERROR,
        }
    }

    pub fn machine_code(&self) -> &'static str {
        match self {
            Self::ManifestMissing(_) | Self::AppOffline(_) => "APP_OFFLINE",
            Self::AuthFailed => "AUTH_FAILED",
            Self::ManifestInvalid(_) => "MANIFEST_INVALID",
            Self::PayloadTooLarge(_) => "PAYLOAD_TOO_LARGE",
            Self::UpstreamError(_) => "UPSTREAM_ERROR",
        }
    }
}

impl fmt::Display for ShimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ManifestMissing(m) => write!(f, "Cartridge is not running: {m}"),
            Self::ManifestInvalid(m) => write!(f, "invalid Cartridge session manifest: {m}"),
            Self::AppOffline(m) => write!(f, "Cartridge is not reachable: {m}"),
            Self::AuthFailed => write!(f, "Cartridge rejected session authentication (401)"),
            Self::PayloadTooLarge(m) => write!(f, "payload exceeds limit: {m}"),
            Self::UpstreamError(m) => write!(f, "upstream MCP error: {m}"),
        }
    }
}

impl std::error::Error for ShimError {}
