#[global_allocator]
static ALLOC: rusty_alloc_api::RustyAlloc = rusty_alloc_api::RustyAlloc;

use std::process::exit;

fn main() {
  log_init::init();
  exit(bbb::run_cli());
}
