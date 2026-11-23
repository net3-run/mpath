mod addr;
mod mock;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}
