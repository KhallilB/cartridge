#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod error;
pub mod manifest;
pub mod proxy;
pub mod transport;

pub fn shim_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
