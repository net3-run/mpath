//! End-to-end tests for `bbb`, split by area: daemon lifecycle, roaming and
//! transport fallback, embedded SSH bootstrap, and the CLI session surface.

mod cli;
mod common;
mod daemon;
mod roam;
mod ssh;
