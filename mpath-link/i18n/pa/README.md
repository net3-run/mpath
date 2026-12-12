# ਰਨਟਾਈਮ ਡਾਟਾਗ੍ਰਾਮ ਲਿੰਕ ਨਹੀਂ

ਟ੍ਰਾਂਸਪੋਰਟ ਲੇਅਰ ਲਈ ਸਾਕੇਟ ਅਸ਼ਰਾਬਦਾ ਕਰਨ ਵਾਲਾ ਲਿੰਕ ਮਾਡਲ ਪਰਿਭਾਸ਼ਿਤ ਕਰਦਾ ਹੈ: `LinkAddr` / `LinkMeta` ਪਤਾ, MTU ਅਤੇ ਸਮਰੱਥਾ ਦਾ ਵਰਣਨ ਕਰਦੇ ਹਨ, `AsyncLink` / `OwnedBuf` ਮਾਲਕੀ ਵਾਪਸੀ ਵਾਲੇ ਅਸਮਾਨ ਭੇਜਣ-ਪ੍ਰਾਪਤ ਕਰਨ ਦਾ ਵਰਣਨ ਕਰਦੇ ਹਨ।

ਮਲਟੀ-ਪਾਥ ਇੰਜਣ `LinkAddr` ਅਨੁਸਾਰ ਲਿੰਕ ਚੁਣਦਾ ਹੈ, `LinkCaps` ਅਨੁਸਾਰ ਬੈਚ ਪ੍ਰੋਸੈਸਿੰਗ, GSO, ECN ਅਤੇ MTU ਖੋਜ ਫੈਸਲਾ ਕਰਦਾ ਹੈ, ਨੀਵੇਂ ਪੱਧਰ 'ਤੇ UDP, TCP, ਰਿਲੇ ਜਾਂ ਮੈਮੋਰੀ ਲੂਪਬੈਕ ਹੈ ਜਾਂ ਨਹੀਂ, ਇਸ ਬਾਰੇ ਪੂਛਣ ਦੀ ਲੋੜ ਨਹੀਂ।

ਵਾਇਰ ਫਾਰਮੈਟ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ਦੁਆਰਾ ਅਨੁਸਥਾਪਿਤ ਹੈ; ਅਸਮਾਨ ਡਰਾਈਵ [hio](https://atomgit.com/net3/hio) ਨਾਲ ਜੋੜੇ ਜਾ ਸਕਦੇ ਹਨ।

## ਵਰਤੋਂ ਅਤੇ ਇੰਟਰਫੇਸ

```rust
//! `LinkAddr` ਅਤੇ `LinkMeta` ਨੂੰ ਬਣਾਉਣ ਅਤੇ ਅੱਗੇ-ਪਿੱਛੇ ਕੋਡ-ਡੀਕੋਡ ਕਰਨ ਦਾ ਪ੍ਰਦਰਸ਼ਨ।

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // ਕੋਡਿੰਗ ਤੋਂ ਬਾਅਦ ਉਸੇ ਬਫ਼ਰ ਤੋਂ ਡੀਕੋਡ ਕਰਨ 'ਤੇ, ਪਤਾ ਪੂਰੀ ਤਰ੍ਹਾਂ ਮੁੜ-ਸਥਾਪਿਤ ਹੋਣਾ ਚਾਹੀਦਾ ਹੈ
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // ਲਿੰਕ ਬਾਈਡ ਕਰਨ ਨਾਲ ਸਥਿਰ ਮੀਟਾ-ਤਾਦਾਦਾਂ ਇੱਕੋ ਵਾਰ ਭਰੋ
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

### `LinkAddr` ਅਤੇ `LinkMeta`

`LinkAddr` ਇੱਕੋ ਲੇਆਊਟ ਨਾਲ ਵਿਵਿਧ ਲਿੰਕ ਪਤਿਆਂ ਨੂੰ ਦਰਸਾਉਂਦਾ ਹੈ: `kind`, `port_hint`, 16 ਬਾਈਟ `ip` (IPv4 ਨੂੰ `::ffff:a.b.c.d` ਵਜੋਂ ਸੰਭਾਲਿਆ ਜਾਂਦਾ ਹੈ) ਅਤੇ `scope_id`, ਨਿਰਧਾਰਿਤ ਲੰਬਾਈ ਕੋਡਿੰਗ `ADDR_WIRE_LEN` ਬਾਈਟ।

`unspec(kind)` ਪਲੇਸਹੋਲਡਰ ਪਤਾ ਬਣਾਉਂਦਾ ਹੈ; `loopback_v4(port)` `127.0.0.1` ਦਾ IPv4 ਲੂਪਬੈਕ ਲਿੰਕ ਪਤਾ ਬਣਾਉਂਦਾ ਹੈ, ਟੈਸਟਿੰਗ ਅਤੇ ਲੂਪਬੈਕ ਬੇਨਚਮਾਰਕ ਲਈ; `from_socket_addr` / `from_tcp_addr` `SocketAddr` ਤੋਂ ਬਣਾਉਂਦੇ ਹਨ; `to_socket_addr` ਸਿਰਫ਼ UDP/TCP ਪਤਿਆਂ ਲਈ ਨਤੀਜਾ ਵਾਪਸ ਕਰਦਾ ਹੈ; `is_v4_mapped` IPv4 ਮੈਪਡ ਪ੍ਰਿਫਿਕਸ ਦੀ ਜਾਂਚ ਕਰਦਾ ਹੈ।

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ਜਾਂਚ ਕਰਦੇ ਹਨ ਕਿ ਕੀ ਪਤਾ ਵਿਸ਼ਵ-ਵਿਆਪੀ ਰਾਊਟੇਬਲ ਹੈ, ਪ੍ਰਾਈਵੇਟ ਸੇਗਮੈਂਟ, CGNAT, Fake-IP, ਲੂਪਬੈਕ, ਲਿੰਕ-ਲੋਕਲ ਅਤੇ ਡੌਕੂਮੈਂਟ ਪਤਿਆਂ ਨੂੰ ਬਾਹਰ ਰੱਖਦੇ ਹਨ; `mpath-pubip` ਅਤੇ `mpath-doh` ਇਸ ਜਾਂਚ ਦੁਬਾਰਾ ਵਰਤਦੇ ਹਨ।

`LinkMeta` ਬਾਈਡਿੰਗ ਤੋਂ ਬਾਅਦ ਨਹੀਂ ਬਦਲਣ ਵਾਲਾ ਵਰਣਨ ਹੈ: ਲਿੰਕ ਨੰਬਰ `id`, ਕਿਸਮ `kind`, ਸਮਰੱਥਾ `caps`, ਇੱਕ-ਪੈਕੇਟ ਸਿਮੀਤੀ `mtu`, GSO ਵੱਡੇ ਖੰਡਾਂ ਦੀ ਗਿਣਤੀ `gso_max_seg` ਅਤੇ ਸਥਾਨਕ ਪਤਾ `local`।

### ਵਿਕਲਿਪਕ IP ਕੋਡ-ਡੀਕੋਡਿੰਗ

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 ਬਾਈਟ ਫੈਮਿਲੀ ਚਿੰਨ੍ਹ (`0` / `4` / `6`) + 4/16 ਬਾਈਟ ਪਤਾ ਨਾਲ ਵਿਕਲਿਪਕ IPv4/IPv6 ਐਂਡਪੁਆਇੰਟ ਕੋਡਿੰਗ ਕਰਦੇ ਹਨ, `bbb` ਅਤੇ `msync` ਦੀ ਕੰਟਰੋਲ-ਪਲੇਨ ਪੇਜ਼ਾਂ ਲਈ ਦੁਬਾਰਾ ਵਰਤੋਂ ਲਈ।

### `LinkKind` ਅਤੇ `LinkCaps`

`LinkKind` `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` ਅਤੇ `Custom` ਨੂੰ ਡੱਕਦਾ ਹੈ; `is_udp` / `is_tcp` / `is_socket` ਸ਼ਾਖਾਵਾਂ ਲਈ ਵਰਤੇ ਜਾਂਦੇ ਹਨ।

`LinkCaps` `u16` ਸਮਰੱਥਾ ਬਿੱਟ ਹੈ:

- `BATCH_SEND` / `BATCH_RECV`: ਬੈਚ ਭੇਜਣ-ਪ੍ਰਾਪਤ ਕਰਨ।
- `GSO` / `GRO`: ਭੇਜਣ-ਖੰਡ ਊਨਲੋਡਿੰਗ ਅਤੇ ਪ੍ਰਾਪਤ-ਐਗਰੇਗੇਸ਼ਨ।
- `ECN`: ECN ਚਿੰਨ੍ਹ ਪੜ੍ਹਨ-ਲੇਖਣ ਯੋਗ।
- `IPV6`: IPv6 ਲਿੰਕ।
- `LOCAL_ONLY`: ਸਿਰਫ਼ ਇਸੇ ਮਸ਼ੀਨ ਲਈ ਉਪਲੱਬਧ।
- `RELIABLE_STREAM`: ਭਰੋਸੇਮੰਦ ਕ੍ਰਮਬੱਧਤਾ ਵਾਲਾ ਸਟ੍ਰੀਮ ਵਹਿਕ, ਪੈਕੇਟ-ਸਤਹ ਦੁਬਾਰਾ-ਭੇਜਣ ਅਤੇ ਕੰਗਸ਼ਨ-ਕੰਟਰੋਲ ਛੱਡ ਦਿੰਦਾ ਹੈ।
- `MULTIPLEX_RELAY`: ਰਿਲੇ ਮਲਟੀਪਲੈਕਸ ਫਰੇਮ ਫਾਰਮੈਟ।
- `MAY_FRAGMENT`: ਅਖੰਡਿਤ ਖ਼ਾਤਰਾ ਨਹੀਂ, ਉੱਪਰ ਵੱਲ MTU ਖੋਜ ਛੱਡ ਦਿੰਦਾ ਹੈ।

### `RxMeta`

ਪ੍ਰਾਪਤੀ-ਸੰਪੂਰਨ ਮੀਟਾ-ਤਾਦਾਦ: `len` ਕਾਰਗੁਜ਼ਾਰ ਬਾਈਟਾਂ, `src` ਵਿਰੋਧੀ-ਪੱਖ ਦਾ ਪਤਾ, `gso_seg` ਐਗਰੀਗੇਟਿਡ ਖੰਡਾਂ ਦੀ ਗਿਣਤੀ, `ecn` ECN ਬਿੱਟ, `head` ਪਲੇਨ-ਟੈਕਸਟ ਸ਼ੁਰੂਆਤ-ਓਫ਼ਸੈੱਟ ਅਤੇ `buf_idx` ਸਲੋਟ-ਇੰਡੈਕਸ। `plain` ਉਨ੍ਹਾਂ ਡਿਫਾਲਟ ਮੁੱਲ ਬਣਾਉਂਦਾ ਹੈ ਜਿਨ੍ਹਾਂ ਵਿੱਚ ਕੋਈ ਊਨਲੋਡਿੰਗ ਜਾਣਕਾਰੀ ਨਹੀਂ।

### `AsyncLink` ਅਤੇ `OwnedBuf`

`OwnedBuf` ਪੂਲਿੰਗ ਬਫ਼ਰ ਦਾ ਮਾਲਕੀ ਅਦਾਰਕ ਹੈ: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ਗਮਾਨ ਲਾਗੂ ਨਹੀਂ ਤਾਂ `false` ਵਾਪਸ), `truncate`, `capacity`, ਅਤੇ ਵਿਕਲਿਪਕ `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`। `Vec<u8>` ਨੇ ਇਹ ਖ਼ਾਸੀਅਤ ਲਾਗੂ ਕੀਤੀ ਹੈ।

`AsyncLink<B: OwnedBuf>` ਰਨਟਾਈਮ ਨਾਲ ਬਾਈਡ ਨਹੀਂ ਕਰਦਾ, ਵਾਪਸ ਕੀਤੇ future ਵਿੱਚ `Send` ਸੀਮਾ ਨਹੀਂ:

- `meta`: `&LinkMeta` ਵਾਪਸ ਕਰਦਾ ਹੈ।
- `send_to(dst, buf)` / `recv_from(buf)`: ਭੇਜਣ-ਪ੍ਰਾਪਤੀ ਤੋਂ ਬਾਅਦ ਬਫ਼ਰ ਵਾਪਸ ਕਰਦਾ ਹੈ, `(ਨਤੀਜਾ, buf)` ਵਾਪਸ ਕਰਦਾ ਹੈ।
- `recv_meta_from(buf)`: `RxMeta` ਦੇ ਨਾਲ; `recv_meta_bytes` ਸਿੱਧਾ `BytesMut` ਵਿੱਚ ਪ੍ਰਾਪਤ ਕਰਦਾ ਹੈ, ਅਸੰਗਤ ਬੈਕ-ਏੰਡ `Unsupported` ਵਾਪਸ ਕਰਦਾ ਹੈ।
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: ਗ਼ੈਰ-ਬਲਾਕਿੰਗ ਤੇਜ਼ ਪਾਥ, `None` ਦਾ ਮਤਲਬ `WouldBlock` ਜਾਂ ਅਸੰਗਤ ਹੈ।
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: ਮੋਲੀ-ਖ਼ਾਤਰਾ, ਅਸਥਾਨਕ ਇੰਕੈਪਸੂਲੇਸ਼ਨ ਅਤੇ ਤਿਆਰ ਬਫ਼ਰ ਭੇਜਣ।
