//! Append-only journal and its tear-resistant replay result.

use ihash::hash128;

use super::*;

pub struct Replay {
  pub record_li: Vec<Vec<u8>>,
  /// Length of the longest prefix that decodes as intact records.
  pub good_len: u64,
  /// True when bytes past `good_len` could not be decoded (torn tail).
  pub torn: bool,
}

/// Append-only, `fsync`-per-record journal.
#[derive(Debug)]
pub struct Wal {
  path: PathBuf,
  file: Option<File>,
  bytes: u64,
}

impl Wal {
  pub fn new(path: PathBuf) -> Self {
    Self {
      path,
      file: None,
      bytes: 0,
    }
  }

  pub fn bytes(&self) -> u64 {
    self.bytes
  }

  /// Current journal length on disk (`0` when it does not exist yet).
  pub fn file_len(&self) -> u64 {
    fs::metadata(&self.path).map_or(0, |meta| meta.len())
  }

  /// Reads every intact record and reports where the durable prefix ends.
  pub fn replay(&self) -> Result<Replay> {
    let raw = match fs::read(&self.path) {
      Ok(raw) => raw,
      Err(err) if err.kind() == ErrorKind::NotFound => {
        return Ok(Replay {
          record_li: Vec::new(),
          good_len: 0,
          torn: false,
        });
      }
      Err(err) => return Err(err.into()),
    };
    let mut record_li = Vec::new();
    let mut off = 0usize;
    let mut torn = false;
    while off < raw.len() {
      if raw.len() - off < 4 {
        torn = true;
        break;
      }
      let body_len = u32::from_be_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]);
      let body_len = usize::try_from(body_len).unwrap_or(MAX_RECORD_LEN + 1);
      if body_len == 0 || body_len > MAX_RECORD_LEN {
        torn = true;
        break;
      }
      let body_end = off + 4 + body_len;
      let frame_end = body_end + RECORD_TAIL_LEN;
      if frame_end > raw.len() {
        torn = true;
        break;
      }
      let body = &raw[off + 4..body_end];
      if raw[body_end..frame_end] != hash128(body).to_be_bytes() {
        torn = true;
        break;
      }
      record_li.push(body.to_vec());
      off = frame_end;
    }
    let torn = torn || off != raw.len();
    Ok(Replay {
      record_li,
      good_len: off as u64,
      torn,
    })
  }

  /// Appends one framed record without a barrier.
  ///
  /// The chunk cache journals one record per file, so a hardware barrier here
  /// would cost a drive flush per file. The bytes still reach the page cache
  /// (surviving a process crash); [`Self::append_batch`] and
  /// [`Self::truncate`]/checkpoint supply the durable barrier. Losing the tail
  /// to a power cut only costs a cache miss, never wrong metadata.
  pub fn append(&mut self, body: &[u8]) -> Result<()> {
    self.write_records([body], false)
  }

  /// Appends many framed records with a single data sync.
  ///
  /// Used by delta state saves so a session's changed entries reach disk in one
  /// barrier instead of one `fsync` per key.
  pub fn append_batch<'a>(&mut self, bodies: impl IntoIterator<Item = &'a [u8]>) -> Result<()> {
    self.write_records(bodies, true)
  }

  fn write_records<'a>(
    &mut self,
    bodies: impl IntoIterator<Item = &'a [u8]>,
    durable: bool,
  ) -> Result<()> {
    let mut wrote = false;
    for body in bodies {
      if body.is_empty() || body.len() > MAX_RECORD_LEN {
        return Err(Error::Protocol);
      }
      if self.file.is_none() {
        if let Some(parent) = self.path.parent() {
          fs::create_dir_all(parent)?;
        }
        self.file = Some(
          OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?,
        );
      }
      let Some(file) = self.file.as_mut() else {
        return Err(Error::Protocol);
      };
      let len = u32::try_from(body.len()).unwrap_or(u32::MAX).to_be_bytes();
      file.write_all(&len)?;
      file.write_all(body)?;
      file.write_all(&hash128(body).to_be_bytes())?;
      self.bytes = self
        .bytes
        .saturating_add(4 + body.len() as u64 + RECORD_TAIL_LEN as u64);
      wrote = true;
    }
    if let (true, true, Some(file)) = (wrote, durable, self.file.as_ref()) {
      sync_file_durable(file)?;
    }
    Ok(())
  }

  pub fn truncate(&mut self) -> Result<()> {
    self.file = None;
    self.bytes = 0;
    truncate_file(&self.path)
  }
}
