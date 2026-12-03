#![cfg_attr(docsrs, feature(doc_cfg))]

//! Pure-Rust `hio`-native SSHv2 client and control-plane bootstrap for `mpath`.
//!
//! Implements key exchange (`curve25519-sha256`), AEAD packet framing
//! (`chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com`,
//! `aes128-gcm@openssh.com`), OpenSSH config and `known_hosts` resolution,
//! Unix `ssh-agent` + keyfile + password authentication, and exec channels
//! carrying [`mpath_ctl::ControlMsg`] envelopes directly over `hio` I/O
//! without spawning an external `ssh` subprocess or depending on `tokio`.

mod agent;
mod auth;
mod cipher;
mod client;
mod config;
mod ctl;
mod error;
mod kex;
mod known_host;
mod transport;
mod wire;

#[cfg(feature = "test-util")]
pub mod test_util;

pub use auth::{DEFAULT_HANDSHAKE_TIMEOUT, DEFAULT_REKEY_BYTE, SshAuthConfig};
pub use cipher::CipherKind;
pub use client::{SshClient, SshExecChannel};
pub use config::{
  RemoteSpec, RequestTty, SshConfigRule, SshTarget, load_ssh_config, parse_jump_spec,
  parse_remote_spec, parse_ssh_config, parse_ssh_config_in_dir,
};
pub use ctl::{CTL_PRELUDE, SshControlChannel, StdioControlChannel, shell_quote};
pub use error::{Error, Result};
pub use known_host::{HostKeyPolicy, verify_known_host};
