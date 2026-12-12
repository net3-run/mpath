# ರನ್‌ಟೈಮ್ ಡೇಟಾ ಗ್ರಾಮ್ಗಳಿಲ್ಲದ ಲಿಂಕ್

ಸಾಂದಾರಣಾ ಪದರಕ್ಕೆ ಸಾಕೆಟ್ ಅನುಷ್ಠಾನದಿಂದ ವಿಚ್ಛೇದಿತ ಲಿಂಕ್ ಮಾದರಿಯನ್ನು ವ್ಯಾಖ್ಯಾನಿಸಿ: `LinkAddr` / `LinkMeta` ವಿಳಾಸ, MTU ಮತ್ತು ಸಾಮರ್ಥ್ಯಗಳನ್ನು ವಿವರಿಸುತ್ತವೆ, `AsyncLink` / `OwnedBuf` ಮಾಲೀಕತ್ವವನ್ನು ಹಿಂತಿರುಗಿಸುವ ಅಸಿಂಕ್ರನಸ್ ಸಾಂದಾರಣೆ ಮತ್ತು ಸ್ವೀಕಾರವನ್ನು ವಿವರಿಸುತ್ತವೆ.

ಬಹು-ಮಾರ್ಗ ಎಂಜಿನ್ `LinkAddr` ಆಧಾರದಲ್ಲಿ ಲಿಂಕ್ ಅನ್ನು ಆಯ್ಕೆಮಾಡಿ, `LinkCaps` ಆಧಾರದಲ್ಲಿ ಬ್ಯಾಚ್ ಪ್ರಸ್ತುತಿ, GSO, ECN ಮತ್ತು MTU ಪತ್ತೆಯನ್ನು ನಿರ್ಧರಿಸುತ್ತದೆ; ಅಡಿಮಟ್ಟದಲ್ಲಿ UDP, TCP, ರಿಲೇ ಅಥವಾ ಮೆಮೊರಿ ಲೂಪ್‌ಬ್ಯಾಕ್ ಎಂಬುದನ್ನು ತಿಳಿದಿರುವ ಅಗತ್ಯವಿಲ್ಲ.

ಲೈನ್ ಫಾರ್ಮ್ಯಾಟ್ ಅನ್ನು [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ಅನುಷ್ಠಾನಗೊಳಿಸುತ್ತದೆ; ಅಸಿಂಕ್ರನಸ್ ಡ್ರೈವರ್ ಅನ್ನು [hio](https://atomgit.com/net3/hio) ಜೊತೆ ಸಂಯೋಜಿಸಬಹುದು.

## ಬಳಕೆ ಮತ್ತು ಇಂಟರ್‌ಫೇಸ್

```rust
//! `LinkAddr` ಮತ್ತು `LinkMeta` ಅನ್ನು ರಚಿಸಿ, ಹೋಗಿ-ಬಂದು ಎನ್‌ಕೋಡ್ ಮತ್ತು ಡಿಕೋಡ್ ಮಾಡುವ ಪ್ರದರ್ಶನ.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // ಎನ್‌ಕೋಡ್ ಮಾಡಿದ ನಂತರ ಅದೇ ಬಫರ್‌ನಿಂದ ಡಿಕೋಡ್ ಮಾಡಿದಾಗ, ವಿಳಾಸವು ಸಂಪೂರ್ಣವಾಗಿ ಮರಳಿ ಸಿಗಬೇಕು
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // ಲಿಂಕ್ ಅನ್ನು ಬೈಂಡ್ ಮಾಡುವಾಗ ಸ್ಥಿರ ಮೆಟಾ-ಮಾಹಿತಿಯನ್ನು ಒಮ್ಮೆಲೇ ತುಂಬಿ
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

### `LinkAddr` ಮತ್ತು `LinkMeta`

`LinkAddr` ವಿವಿಧ ಲಿಂಕ್ ವಿಳಾಸಗಳನ್ನು ಏಕೀಕೃತ ವಿನ್ಯಾಸದಲ್ಲಿ ಪ್ರತಿನಿಧಿಸುತ್ತದೆ: `kind`, `port_hint`, 16 ಬೈಟ್ `ip` (IPv4 ಅನ್ನು `::ffff:a.b.c.d` ಆಗಿ ಸಂಗ್ರಹಿಸಲಾಗುತ್ತದೆ) ಮತ್ತು `scope_id`, ಸ್ಥಿರ-ದೈರ್ಘ್ಯದ ಎನ್‌ಕೋಡಿಂಗ್ `ADDR_WIRE_LEN` ಬೈಟ್‌ಗಳನ್ನು ಬಳಸುತ್ತದೆ.

`unspec(kind)` ಒಂದು ಸ್ಥಾನಧಾರಕ ವಿಳಾಸವನ್ನು ರಚಿಸುತ್ತದೆ; `loopback_v4(port)` ಪರೀಕ್ಷೆ ಮತ್ತು ಲೂಪ್‌ಬ್ಯಾಕ್ ಮಾನದಂಡಕ್ಕಾಗಿ `127.0.0.1` IPv4 ಲೂಪ್‌ಬ್ಯಾಕ್ ಲಿಂಕ್ ವಿಳಾಸವನ್ನು ರಚಿಸುತ್ತದೆ; `from_socket_addr` / `from_tcp_addr` `SocketAddr` ನಿಂದ ರಚಿಸುತ್ತವೆ; `to_socket_addr` UDP/TCP ವಿಳಾಸಗಳಿಗೆ ಮಾತ್ರ ಫಲಿತಾಂಶವನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ; `is_v4_mapped` IPv4 ಮ್ಯಾಪ್ಪಿಂಗ್ ಪೂರ್ವಪದವಿದೆಯೇ ಎಂಬುದನ್ನು ಪರಿಶೀಲಿಸುತ್ತದೆ.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ವಿಳಾಸವು ಜಾಗತಿಕವಾಗಿ ರೂಟಿಂಗ್ ಮಾಡಬಹುದಾದದ್ದೇ ಎಂಬುದನ್ನು ಪರಿಶೀಲಿಸುತ್ತವೆ; ಖಾಸಗಿ ನೆಟ್‌ವರ್ಕ್ ಪ್ರದೇಶಗಳು, CGNAT, Fake-IP, ಲೂಪ್‌ಬ್ಯಾಕ್, ಲಿಂಕ್-ಲೋಕಲ್ ಮತ್ತು ದಾಖಲಾತಿ ವಿಳಾಸಗಳನ್ನು ಹೊರತುಪಡಿಸುತ್ತವೆ; `mpath-pubip` ಮತ್ತು `mpath-doh` ಈ ಪರಿಶೀಲನಾ ಸಮೂಹವನ್ನು ಮರುಬಳಕೆ ಮಾಡುತ್ತವೆ.

`LinkMeta` ಬೈಂಡ್ ಮಾಡಿದ ನಂತರ ಬದಲಾಗದ ವಿವರಣೆಯಾಗಿದೆ: ಲಿಂಕ್ ಸಂಖ್ಯೆ `id`, ವಿಧ `kind`, ಸಾಮರ್ಥ್ಯ `caps`, ಒಂದು ಪ್ಯಾಕೆಟ್‌ನ ಗರಿಷ್ಠ ಗಾತ್ರ `mtu`, GSO ಗರಿಷ್ಠ ಸೆಗ್‌ಮೆಂಟ್ ಸಂಖ್ಯೆ `gso_max_seg` ಮತ್ತು ಸ್ಥಳೀಯ ವಿಳಾಸ `local`.

### ವೈಕಲ್ಪಿಕ IP ಎನ್‌ಕೋಡಿಂಗ್ ಮತ್ತು ಡಿಕೋಡಿಂಗ್

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 ಬೈಟ್ ಫ್ಯಾಮಿಲಿ ಗುರುತು (`0` / `4` / `6`) + 4/16 ಬೈಟ್ ವಿಳಾಸ ಎನ್‌ಕೋಡಿಂಗ್ ಬಳಸಿ ವೈಕಲ್ಪಿಕ IPv4/IPv6 ಎಂಡ್‌ಪಾಯಿಂಟ್‌ಗಳನ್ನು ಎನ್‌ಕೋಡ್ ಮಾಡುತ್ತವೆ; ಇದನ್ನು `bbb` ಮತ್ತು `msync` ನಿಯಂತ್ರಣ-ಮುಖದ ಸಂದೇಶಗಳು ಮರುಬಳಕೆ ಮಾಡುತ್ತವೆ.

### `LinkKind` ಮತ್ತು `LinkCaps`

`LinkKind` ಅನ್ನು `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` ಮತ್ತು `Custom` ಒಳಗೊಂಡಿವೆ; `is_udp` / `is_tcp` / `is_socket` ಶಾಖೆಗಳಿಗೆ ಬಳಸಲಾಗುತ್ತದೆ.

`LinkCaps` ಒಂದು `u16` ಸಾಮರ್ಥ್ಯ ಬಿಟ್‌ಗಳಾಗಿದೆ:

- `BATCH_SEND` / `BATCH_RECV`: ಬ್ಯಾಚ್ ಸಾಂದಾರಣೆ ಮತ್ತು ಸ್ವೀಕಾರ.
- `GSO` / `GRO`: ಸಾಂದಾರಣೆ ಸೆಗ್‌ಮೆಂಟೇಶನ್ ಅನ್‌ಲೋಡಿಂಗ್ ಮತ್ತು ಸ್ವೀಕಾರ ಸಂಯೋಜನೆ.
- `ECN`: ECN ಗುರುತುಗಳನ್ನು ಓದಬಹುದು ಮತ್ತು ಬರೆಯಬಹುದು.
- `IPV6`: IPv6 ಲಿಂಕ್.
- `LOCAL_ONLY`: ಸ್ಥಳೀಯ ಮೆಷಿನ್‌ನಲ್ಲಿ ಮಾತ್ರ ಲಭ್ಯ.
- `RELIABLE_STREAM`: ವಿಶ್ವಾಸಾರ್ಹ ಕ್ರಮಬದ್ಧ ಪ್ರವಾಹ ವಾಹಕ; ಪ್ಯಾಕೆಟ್-ಮಟ್ಟದ ಮರುಸಾಂದಾರಣೆ ಮತ್ತು ಕಾಂಜೆಷನ್ ನಿಯಂತ್ರಣವನ್ನು ತಪ್ಪಿಸುತ್ತದೆ.
- `MULTIPLEX_RELAY`: ರಿಲೇ ಮಲ್ಟಿಪ್ಲೆಕ್ಸಿಂಗ್ ಫ್ರೇಮ್ ಫಾರ್ಮ್ಯಾಟ್.
- `MAY_FRAGMENT`: ಫ್ರಾಗ್‌ಮೆಂಟೇಶನ್ ಇಲ್ಲದಿರುವುದನ್ನು ಖಚಿತಪಡಿಸಲು ಸಾಧ್ಯವಿಲ್ಲ; ಮೇಲ್ಮುಖ MTU ಪತ್ತೆಯನ್ನು ತಪ್ಪಿಸುತ್ತದೆ.

### `RxMeta`

ಸ್ವೀಕಾರ ಪೂರ್ಣತೆಯ ಮೆಟಾ-ಮಾಹಿತಿ: `len` ವ್ಯಾಪಕ ಬೈಟ್‌ಗಳ ಸಂಖ್ಯೆ, `src` ಎದುರಾಳಿ ವಿಳಾಸ, `gso_seg` ಸಂಯೋಜಿತ ಸೆಗ್‌ಮೆಂಟ್‌ಗಳ ಸಂಖ್ಯೆ, `ecn` ECN ಬಿಟ್‌ಗಳು, `head` ಪ್ಲೇನ್‌ಟೆಕ್ಸ್ಟ್ ಆರಂಭದ ಆಫ್‌ಸೆಟ್ ಮತ್ತು `buf_idx` ಸ್ಲಾಟ್ ಸೂಚ್ಯಂಕ. `plain` ಯಾವುದೇ ಅನ್‌ಲೋಡಿಂಗ್ ಮಾಹಿತಿಯಿಲ್ಲದ ಡೀಫಾಲ್ಟ್ ಮೌಲ್ಯವನ್ನು ರಚಿಸುತ್ತದೆ.

### `AsyncLink` ಮತ್ತು `OwnedBuf`

`OwnedBuf` ಪೂಲ್ ಮಾಡಿದ ಬಫರ್‌ನ ಮಾಲೀಕತ್ವ ಅಮೂರ್ತೀಕರಣ: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ಸಾಮರ್ಥ್ಯ ಸಾಲದಿದ್ದರೆ `false` ಹಿಂತಿರುಗಿಸುತ್ತದೆ), `truncate`, `capacity`, ಹಾಗೂ ವೈಕಲ್ಪಿಕ `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` ಈ ಟ್ರೇಟ್ ಅನ್ನು ಈಗಾಗಲೇ ಅನುಷ್ಠಾನಗೊಳಿಸಿದೆ.

`AsyncLink<B: OwnedBuf>` ರನ್‌ಟೈಮ್ ಅನ್ನು ಬೈಂಡ್ ಮಾಡುವುದಿಲ್ಲ; ಹಿಂತಿರುಗಿಸುವ future `Send` ನಿರ್ಬಂಧವನ್ನು ಹೊಂದಿರುವುದಿಲ್ಲ:

- `meta`: `&LinkMeta` ಅನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ.
- `send_to(dst, buf)` / `recv_from(buf)`: ಸಾಂದಾರಣೆ/ಸ್ವೀಕಾರದ ನಂತರ ಬಫರ್ ಅನ್ನು ಹಿಂತಿರುಗಿಸಿ, `(ಫಲಿತಾಂಶ, buf)` ಅನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ.
- `recv_meta_from(buf)`: `RxMeta` ಜೊತೆಗೆ; `recv_meta_bytes` ನೇರವಾಗಿ `BytesMut` ಗೆ ಸ್ವೀಕರಿಸುತ್ತದೆ; ಬೆಂಬಲಿಸದ ಬ್ಯಾಕೆಂಡ್‌ಗಳು `Unsupported` ಅನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತವೆ.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: ನಾನ್‌ಬ್ಲಾಕಿಂಗ್ ವೇಗದ ಮಾರ್ಗಗಳು; `None` ಎಂದರೆ `WouldBlock` ಅಥವಾ ಬೆಂಬಲವಿಲ್ಲ.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: ಹೆಡ್‌ರೂಮ್ ಮೀಸಲಿಡಿ, ಸ್ಥಳದಲ್ಲೇ ಎನ್‌ಕ್ಯಾಪ್ಸುಲೇಟ್ ಮಾಡಿ ಮತ್ತು ಈಗಾಗಲೇ ಸಿದ್ಧಪಡಿಸಿದ ಬಫರ್ ಅನ್ನು ಸಾಂದಾರಿಸಿ.
