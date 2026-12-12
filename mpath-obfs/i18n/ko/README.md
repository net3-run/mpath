# `ihash` 기반 데이터그램 난변화 및 데멀플렉싱

`mpath-obfs`는 멀티패스 전송을 위한 경량 스트림 난변화, 태그 무결성 검증 및 공유 포트 기반 `O(1)` 세션 라우팅을 제공하며, [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)와 결합하면 임의의 제로코피 비동기 링크를 직접 래핑할 수 있습니다.

프로토콜은 두 가지 고정 패킷 헤더를 제공합니다: `ihash` 스트림 난변화 모드는 20바이트(`wire_sid(8) | nonce(8) | tag(4)`)이며, AEAD 모드(`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`)는 32바이트(16바이트 인증 태그 추가)입니다. 두 모드 모두 공유 고정 포트에서 `O(1)` 세션 데멀플렉싱을 지원합니다.

## 성능 비교

${ ./bench/overview.md }

## 사용 및 인터페이스

```rust
//! `ObfsKey` 인플레이스 패킷 봉인, `O(1)` 세션 식별 및 인플레이스 패킷 해제를 시연합니다.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // 평문을 인플레이스로 난변화하고 앞 20바이트에 난변화 헤더와 검증 태그를 기입합니다
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // 공유 포트 멀티플렉서는 완전한 세션 상태를 보유하지 않고도 O(1)로 세션 식별자를 추출합니다
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // 태그를 검증하고 평문 슬라이스를 인플레이스로 복원합니다
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

완전한 코드는 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs)를 참조하세요.

### `ObfsKey` 및 프레임 형식

- `ObfsKey::from_uuid(uuid)`: 16바이트 세션 UUID에서 세션 라우팅 ID, 태그 시드 및 난수 솔트를 파생합니다.
- `ObfsKey::peek_session_id(pkt)`: 페이로드를 복호화하지 않고 20바이트 패킷 헤더에서 `session_id()`를 복원합니다.
- `seal_in_place` / `seal_into`: `ihash` 모드에서 방향 구별 nonce, XOR 키스트림 및 32비트 태그를 생성합니다. `ObfsMode`에 AEAD를 활성화하면 `seal_aead_in_place`, `seal_aead256_in_place`, `seal_aegis_in_place`를 추가로 제공합니다.
- `open_in_place` / `open_shift`: 세션 ID와 32비트 태그를 검증하고 인플레이스로 난변화를 해제합니다.
- `open_in_place_table`: 상기 검증에 방향 비트와 다중 송신자 리플레이 테이블을 추가하며, 서버가 동일 세션의 로밍 경로에 하나의 테이블을 재사용하도록 적합합니다.

### `ObfsLink` 링크 래퍼

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)의 `AsyncLink<B>` 트레이트를 구현합니다:

- 송수신 처리는 콜링 측이 반환하는 `OwnedBuf` 내에서 인플레이스 처리 및 검증을 완료하며, 추가 힙 버퍼를 할당하지 않습니다.
- `recv_meta_bytes`는 `BytesMut`에서 직접 인플레이스로 패킷을 해체하며, GRO 세그먼트가 동일한 수신 메모리를 공유합니다. `try_recv_mmsg`는 인플레이스 검증 후 `RxMeta::head`와 `buf_idx`를 통해 제로 복사 방식으로 전달합니다.
- `new_aead`, `new_aead256`, `new_aead256_shared`, `new_aegis`를 통해 AES-128-GCM, 공유 라운드 키를 사용하는 방향성 AES-256-GCM 또는 AEGIS-128L을 활성화할 수 있으며, 각각 `open_aead_in_place`, `open_aead256_in_place`, `open_aegis_in_place`를 제공합니다.
- 모든 생성자는 기본적으로 방향 검증 및 2048비트 슬라이딩 리플레이 윈도우를 활성화합니다. 리플레이 테이블은 8개 송신자부터 필요에 따라 성장하여, 서버 측 멀티패스 및 피어싱 탐색 팽출을 커버합니다. 상위 계층에서 동일한 검증을 이미 수행한 경우에만 `without_replay_guard`로 비활성화합니다.
- 모든 생성자는 `getrandom`을 통해 각 링크에 독립적인 23비트 송신자 ID를 할당하여, 동일 세션의 형제 경로가 nonce를 재사용하지 않도록 합니다. `with_tx_ctr`는 하위 40비트 패킷 시퀀스 번호만 재작성하며, 소진 시 `mpath_link::Error::NonceExhausted`를 반환합니다.
- 기저 링크의 `send_many` 및 Linux GSO 배치 전송 기능을 투명하게 통과시킵니다.

## 성능 평가 상세

${ ./bench/detail.md }
