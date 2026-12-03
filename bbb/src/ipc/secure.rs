//! Private socket-directory creation and verification.

use std::{fs, path::Path};

#[cfg(unix)]
use crate::Error;
use crate::Result;

/// Creates or verifies a private directory owned by this user.
///
/// A predictable `/tmp/bbb-<uid>` path can be pre-created by another local user
/// (or replaced with a symlink), so an existing directory is only trusted when
/// it is not a symlink, resolves to a directory owned by us, and has no group
/// or world permissions.
#[cfg(unix)]
pub(super) fn secure_dir(path: &Path) -> Result<()> {
  use std::{
    fs::DirBuilder,
    io::ErrorKind,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
  };

  // SAFETY: `geteuid` takes no arguments and cannot fail; it only reads the
  // process credential.
  let uid = unsafe { libc::geteuid() };
  if fs::symlink_metadata(path).is_err() {
    match DirBuilder::new().recursive(true).mode(0o700).create(path) {
      Ok(()) => {}
      Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
      Err(err) => return Err(err.into()),
    }
  }
  let lmd = fs::symlink_metadata(path)?;
  if lmd.file_type().is_symlink() {
    return Err(Error::Ipc(format!(
      "socket directory {} must not be a symlink",
      path.display()
    )));
  }
  // Resolve parent symlinks (e.g. `/tmp -> /private/tmp` on macOS) and inspect final directory.
  let real = fs::canonicalize(path)?;
  let md = fs::metadata(&real)?;
  if !md.is_dir() {
    return Err(Error::Ipc(format!(
      "socket directory {} is not a directory",
      real.display()
    )));
  }
  if md.uid() != uid {
    return Err(Error::Ipc(format!(
      "socket directory {} is owned by uid {}, expected {uid}",
      real.display(),
      md.uid()
    )));
  }
  if md.mode() & 0o077 != 0 {
    fs::set_permissions(&real, fs::Permissions::from_mode(0o700))?;
  }
  Ok(())
}

#[cfg(windows)]
pub(super) fn secure_dir(path: &Path) -> Result<()> {
  fs::create_dir_all(path)?;
  Ok(())
}
