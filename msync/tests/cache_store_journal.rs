//! Append-only journal framing, blob addressing and atomic-write regressions.

use std::{
  env::temp_dir,
  fs,
  path::{Path, PathBuf},
};

use msync::{
  ChunkMeta,
  test_support::{
    Replay, Wal, blob_key, blob_path, read_blob, sync_file_all_durable, sync_file_durable,
    write_atomic, write_blob,
  },
};

struct TempDir(PathBuf);

impl TempDir {
  fn new(label: &str) -> Self {
    let mut rnd = [0u8; 8];
    getrandom::fill(&mut rnd).expect("entropy");
    let path = temp_dir().join(format!(
      "msync-store-{label}-{:016x}",
      u64::from_le_bytes(rnd)
    ));
    fs::create_dir_all(&path).expect("create temp dir");
    Self(path)
  }

  fn path(&self) -> &Path {
    &self.0
  }
}

impl Drop for TempDir {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
  }
}

fn chunk(len: u32, seed: u8) -> ChunkMeta {
  ChunkMeta {
    len,
    digest: [seed; 16],
  }
}

#[test]
fn journal_round_trips_and_stops_at_torn_tail() {
  let dir = TempDir::new("wal");
  let path = dir.path().join("journal.log");
  let mut wal = Wal::new(path.clone());
  wal.append(b"first").expect("append first");
  wal.append(b"second").expect("append second");
  let replay: Replay = wal.replay().expect("replay");
  assert_eq!(
    replay.record_li,
    vec![b"first".to_vec(), b"second".to_vec()]
  );
  assert!(!replay.torn);
  let good_len = replay.good_len;

  let raw = fs::read(&path).expect("read journal");
  fs::write(&path, &raw[..raw.len() - 3]).expect("truncate tail");
  let replay = wal.replay().expect("replay torn");
  assert_eq!(replay.record_li, vec![b"first".to_vec()]);
  assert!(replay.torn);
  assert!(replay.good_len < good_len);

  // Corrupt the final record's checksum: recovery keeps only the prefix.
  fs::write(&path, &raw).expect("restore full journal");
  let mut raw = fs::read(&path).expect("read restored journal");
  *raw.last_mut().expect("non-empty") ^= 0xFF;
  fs::write(&path, &raw).expect("write corrupt");
  let replay = wal.replay().expect("replay corrupt");
  assert_eq!(replay.record_li, vec![b"first".to_vec()]);
  assert!(replay.torn);
}

#[test]
fn blob_round_trips_and_is_content_addressed() {
  let dir = TempDir::new("blob");
  let chunk_li = vec![chunk(1024, 1), chunk(2048, 2)];
  let key = blob_key(&chunk_li);
  let other_key = blob_key(&[chunk(1024, 1)]);
  assert_ne!(key, other_key);
  write_blob(dir.path(), key, &chunk_li).expect("write blob");
  assert!(blob_path(dir.path(), key).exists());
  let got = read_blob(dir.path(), key)
    .expect("read blob")
    .expect("present");
  assert_eq!(got, chunk_li);
  assert!(
    read_blob(dir.path(), other_key)
      .expect("read missing")
      .is_none()
  );

  // Truncated blob is rejected instead of returning bogus chunks.
  let path = blob_path(dir.path(), key);
  let raw = fs::read(&path).expect("blob bytes");
  fs::write(&path, &raw[..raw.len() - 1]).expect("truncate blob");
  assert!(read_blob(dir.path(), key).is_err());
}

#[test]
fn atomic_write_replaces_target() {
  let dir = TempDir::new("atomic");
  let path = dir.path().join("index.bin");
  write_atomic(&path, b"old").expect("first write");
  write_atomic(&path, b"new").expect("second write");
  assert_eq!(fs::read(&path).expect("read"), b"new");
}

#[test]
fn durable_barriers_flush_a_real_file() {
  use std::io::Write as _;

  let dir = TempDir::new("barrier");
  let path = dir.path().join("journal.log");
  let mut file = fs::File::create(&path).expect("create");
  file.write_all(b"record").expect("write");
  sync_file_durable(&file).expect("journal barrier");
  sync_file_all_durable(&file).expect("checkpoint barrier");
  drop(file);
  assert_eq!(fs::read(&path).expect("read"), b"record");
}
