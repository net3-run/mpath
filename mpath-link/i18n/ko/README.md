# 런타임 데이터그램 링크

전송 계층을 위해 소켓 구현과 분리된 링크 모델을 정의합니다. `LinkAddr` / `LinkMeta`는 주소, MTU 및 기능을 설명하고, `AsyncLink` / `OwnedBuf`는 소유권을 반환하는 방식의 비동기 송수신을 설명합니다.

멀티패스 엔진은 `LinkAddr`에 따라 링크를 선택하고, `LinkCaps`에 따라 배치 처리, GSO, ECN 및 MTU 탐지를 결정합니다. 하위 계층이 UDP, TCP, 릴레이 또는 메모리 루프백인지 알 필요가 없습니다.

와이어 형식은 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)에서 구현합니다. 비동기 드라이버는 [hio](https://atomgit.com/net3/hio)에 연결할 수 있습니다.

## 사용법 및 인터페이스

```rust
//! `LinkAddr`와 `LinkMeta`를 생성하고 왕복 인코딩/디코딩하는 예시입니다.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // 인코딩 후 동일한 버퍼에서 디코딩하면 주소가 완전히 복원되어야 합니다.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // 링크를 바인딩할 때 정적 메타정보를 한 번에 채웁니다.
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr`와 `LinkMeta`

`LinkAddr`는 통일된 레이아웃으로 다양한 링크 주소를 표현합니다. `kind`, `port_hint`, 16바이트 `ip`(IPv4는 `::ffff:a.b.c.d`로 저장), `scope_id`로 구성되며, 고정 길이 `ADDR_WIRE_LEN`바이트로 인코딩됩니다.

`unspec(kind)`는 자리 표시자 주소를 생성합니다. `loopback_v4(port)`는 테스트 및 루프백 벤치마크용 `127.0.0.1` IPv4 루프백 링크 주소를 구성합니다. `from_socket_addr` / `from_tcp_addr`는 `SocketAddr`로부터 구성합니다. `to_socket_addr`는 UDP/TCP 주소에 대해서만 결과를 반환합니다. `is_v4_mapped`는 IPv4 매핑 접두사를 판단합니다.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip`는 주소가 전역적으로 라우팅 가능한지 판단하며, 사설 네트워크, CGNAT, Fake-IP, 루프백, 링크 로컬 및 문서용 주소를 제외합니다. `mpath-pubip`와 `mpath-doh`는 이 판단 로직을 재사용합니다.

`LinkMeta`는 바인딩 후 변경되지 않는 설명 정보입니다. 링크 식별자 `id`, 유형 `kind`, 기능 `caps`, 패킷당 최대 크기 `mtu`, GSO 최대 분할 수 `gso_max_seg`, 로컬 주소 `local`로 구성됩니다.

### 선택적 IP 인코딩/디코딩

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)`는 1바이트 패밀리 식별자(`0` / `4` / `6`) + 4/16바이트 주소 코딩을 사용하여 선택적 IPv4/IPv6 엔드포인트를 인코딩하며, `bbb`와 `msync`의 제어 평면 메시지에서 재사용됩니다.

### `LinkKind`와 `LinkCaps`

`LinkKind`는 `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory`, `Custom`을 포함합니다. `is_udp` / `is_tcp` / `is_socket`는 분기 처리에 사용됩니다.

`LinkCaps`는 `u16` 기능 비트입니다.

- `BATCH_SEND` / `BATCH_RECV`: 배치 송수신.
- `GSO` / `GRO`: 전송 분할 오프로딩 및 수신 집계.
- `ECN`: ECN 마크를 읽고 쓸 수 있음.
- `IPV6`: IPv6 링크.
- `LOCAL_ONLY`: 로컬에서만 사용 가능.
- `RELIABLE_STREAM`: 신뢰성 있고 순서가 보장되는 스트림 전송 수단으로, 패킷 단위 재전송 및 혼잡 제어를 건너뜀.
- `MULTIPLEX_RELAY`: 릴레이 다중화 프레임 형식.
- `MAY_FRAGMENT`: 분할을 보장할 수 없으므로 상위 MTU 탐지를 건너뜀.

### `RxMeta`

수신 완료 메타정보: `len` 유효 바이트 수, `src` 상대측 주소, `gso_seg` 집계 분할 수, `ecn` ECN 비트, `head` 평문 시작 오프셋, `buf_idx` 슬롯 인덱스. `plain`은 오프로딩 정보가 없는 기본값을 구성합니다.

### `AsyncLink`와 `OwnedBuf`

`OwnedBuf`는 풀링된 버퍼의 소유권 추상화입니다. `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from`(용량 부족 시 `false` 반환), `truncate`, `capacity` 및 선택적 `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`를 제공합니다. `Vec<u8>`는 이미 이 트레이트를 구현했습니다.

`AsyncLink<B: OwnedBuf>`는 런타임에 바인딩되지 않으며, 반환되는 future에는 `Send` 제약이 없습니다.

- `meta`: `&LinkMeta`를 반환합니다.
- `send_to(dst, buf)` / `recv_from(buf)`: 송수신 후 버퍼를 반환하며, `(결과, buf)`를 반환합니다.
- `recv_meta_from(buf)`: `RxMeta`를 함께 반환합니다. `recv_meta_bytes`는 `BytesMut`로 직접 수신하며, 지원하지 않는 백엔드는 `Unsupported`를 반환합니다.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: 비차단 빠른 경로로, `None`은 `WouldBlock` 또는 미지원을 나타냅니다.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: 헤더 예약, 인플레이스 인캡슐레이션 및 준비된 버퍼 전송.
