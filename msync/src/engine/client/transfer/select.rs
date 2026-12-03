//! Remote error mapping.

use super::*;

pub(crate) fn map_remote_error(code: u16, message: String) -> Error {
  if code == 403 && message.contains("seeding") {
    Error::SeedDenied
  } else if code == 403 {
    Error::Permission(message)
  } else if code == 404 {
    Error::NotFound(message)
  } else if code == 409 {
    Error::PackNeedStale(message)
  } else {
    Error::Protocol
  }
}
