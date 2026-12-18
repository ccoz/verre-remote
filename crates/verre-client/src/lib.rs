//! Lightweight pure-Rust remote thin client for Verre.
//!
//! Speaks the exact Verre UI protocol (`verre-proto`, protocol version 1) over HTTP and a single
//! gzip-capable WebSocket connection without bundling any local agent runtimes.

pub mod audio;
pub mod auth;
pub mod error;
pub mod store;
pub mod url;
pub mod ws;

pub use audio::{
    encode_pcm16_le_bytes_to_wav_base64, encode_pcm16_mono_16khz_wav, encode_wav_base64,
};
pub use auth::{new_client_message_id, new_proposed_session, HealthInfo, HttpClient, SessionCheck};
pub use error::{ClientError, Result};
pub use store::{AlertKind, ApplyOutcome, ClientStore, IndexProgress, LocalAlert, ThreadTimeline};
pub use url::{parse_pairing_input, ParsedPairingInput, ServerUrl};
pub use verre_proto;
pub use ws::{ClientNotification, ConnectionState, RemoteClient};
