//! End-to-end tests for `msync`, split by area: loopback sync/CLI and the SSH
//! control-plane bootstrap (which uses the shared `mpath-ssh` mock server).

mod common;
mod local;
mod ssh;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}
