# Runtime-free Datagram Links

Define a link model for the transport layer, decoupled from socket implementations: `LinkAddr` / `LinkMeta` describe addresses, MTU, and capabilities; `AsyncLink` / `OwnedBuf` describe ownership-return-style async I/O.

The multipath engine selects links by `LinkAddr` and determines batching, GSO, ECN, and MTU probing via `LinkCaps`, without needing to know whether the underlying transport is UDP, TCP, relay, or in-memory loopback.

The wire format is implemented by [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); async drivers can plug into [hio](https://atomgit.com/net3/hio).

## Usage and Interfaces

```rust
//! Demo: construct and round-trip encode/decode `LinkAddr` and `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // After encoding, decode from the same buffer; the address should be fully restored.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Fill in static metadata once at link bind time.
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

### `LinkAddr` and `LinkMeta`

`LinkAddr` uses a unified layout for various link addresses: `kind`, `port_hint`, a 16-byte `ip` (IPv4 stored as `::ffff:a.b.c.d`), and `scope_id`; the fixed-length encoding is `ADDR_WIRE_LEN` bytes.

`unspec(kind)` generates a placeholder address; `loopback_v4(port)` constructs an IPv4 loopback link address of `127.0.0.1` for testing and loopback benchmarks; `from_socket_addr` / `from_tcp_addr` construct from `SocketAddr`; `to_socket_addr` returns a result only for UDP/TCP addresses; `is_v4_mapped` checks the IPv4-mapped prefix.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` determine whether an address is globally routable, excluding private ranges, CGNAT, Fake-IP, loopback, link-local, and documentation addresses; `mpath-pubip` and `mpath-doh` reuse this check.

`LinkMeta` is a description that does not change after binding: link ID `id`, type `kind`, capabilities `caps`, per-packet limit `mtu`, GSO max segments `gso_max_seg`, and local address `local`.

### Optional IP Encoding/Decoding

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` encode optional IPv4/IPv6 endpoints using a 1-byte family tag (`0` / `4` / `6`) plus a 4/16-byte address, for reuse in the control-plane messages of `bbb` and `msync`.

### `LinkKind` and `LinkCaps`

`LinkKind` covers `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory`, and `Custom`; `is_udp` / `is_tcp` / `is_socket` are used for branching.

`LinkCaps` is a `u16` capability bitmask:

- `BATCH_SEND` / `BATCH_RECV`: batched send/receive.
- `GSO` / `GRO`: send segmentation offload and receive aggregation.
- `ECN`: ECN marks are read/writable.
- `IPV6`: IPv6 link.
- `LOCAL_ONLY`: available on the local host only.
- `RELIABLE_STREAM`: reliable ordered stream carrier; skips per-packet retransmission and congestion control.
- `MULTIPLEX_RELAY`: multiplexed relay frame format.
- `MAY_FRAGMENT`: fragmentation cannot be ruled out; skips upward MTU probing.

### `RxMeta`

Receive-completion metadata: `len` (valid byte count), `src` (peer address), `gso_seg` (aggregated segment count), `ecn` (ECN bits), `head` (plaintext start offset), and `buf_idx` (slot index). `plain` constructs a default with no offload information.

### `AsyncLink` and `OwnedBuf`

`OwnedBuf` is an ownership abstraction over pooled buffers: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (returns `false` if capacity is insufficient), `truncate`, `capacity`, plus optional `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` implements this trait.

`AsyncLink<B: OwnedBuf>` is not bound to a runtime; returned futures carry no `Send` constraint:

- `meta`: returns `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: returns the buffer after I/O, yielding `(result, buf)`.
- `recv_meta_from(buf)`: includes `RxMeta`; `recv_meta_bytes` receives directly into `BytesMut`; backends that do not support this return `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: non-blocking fast paths; `None` indicates `WouldBlock` or unsupported.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: reserve header space, in-place encapsulation, and send a pre-prepared buffer.
