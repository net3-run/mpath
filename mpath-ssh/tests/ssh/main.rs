//! Integration tests for the pure-Rust SSHv2 client, host-key checks, and control channels.

mod client;
mod common;
mod config;
mod jump;
mod known_host;
mod rekey;
mod session;
mod stdio;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}
