use std::{env, process::exit};

fn main() {
  log_init::init();
  if matches!(
    env::args().nth(1).as_deref(),
    Some("--daemon" | "--direct" | "--serve-session")
  ) {
    exit(bbb::run_cli());
  }
}
