//! Stalled `GetSig` exchanges back off, then expire deterministically.

use std::time::{Duration, Instant};

use ihash::{HashMap, HashMapExt};
use mpath_core::StreamClass;
use msync::{
  CatalogEntry, Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp, empty_chunk_li,
  test_support::{MAX_EAGER_RETRY_CNT, PendingSig, StalledRetry, stalled_sig_retry_li},
};

fn pending_sig(sent_at: Instant, retry_cnt: u8) -> PendingSig {
  let entry = Entry::new(
    SubspaceId::MIN,
    WillowPath::parse("a.bin").expect("valid path"),
    Timestamp::new(0),
    10,
    PayloadDigest::ZERO,
  );
  let mut pending = PendingSig::new(
    CatalogEntry::live(entry, 10, empty_chunk_li()),
    StreamClass::Highspeed,
  );
  pending.sent_at = sent_at;
  pending.retry_cnt = retry_cnt;
  pending
}

#[test]
fn stalled_get_sig_is_resent_with_backoff() {
  let now = Instant::now();
  let base = Duration::from_millis(100);
  let mut map = HashMap::new();
  map.insert(7, pending_sig(now - Duration::from_secs(5), 0));

  let retry_li = stalled_sig_retry_li(&mut map, base, now);
  assert!(matches!(
    retry_li.as_slice(),
    [StalledRetry::ResendSig { file_id: 7, .. }]
  ));
  assert_eq!(map[&7].retry_cnt, 1);
  assert_eq!(map[&7].sent_at, now);
  // A fresh send timestamp suppresses the next scan.
  assert!(stalled_sig_retry_li(&mut map, base, now).is_empty());
}

#[test]
fn exhausted_get_sig_expires() {
  let now = Instant::now();
  let mut map = HashMap::new();
  map.insert(
    9,
    pending_sig(now - Duration::from_secs(5), MAX_EAGER_RETRY_CNT),
  );
  let retry_li = stalled_sig_retry_li(&mut map, Duration::from_millis(100), now);
  assert!(matches!(
    retry_li.as_slice(),
    [StalledRetry::SigExpired { file_id: 9 }]
  ));
}
