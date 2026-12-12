# Walang runtime data para sa link

Para sa transport layer, tinutukoy ang isang link model na hiwalay sa implementasyon ng socket: inilalarawan ng `LinkAddr` / `LinkMeta` ang address, MTU, at mga kakayahan, habang inilalarawan naman ng `AsyncLink` / `OwnedBuf` ang asynchronous na pagpapadala at pagtanggap na nagbabalik ng pagmamay-ari.

Pipiliin ng multi-path engine ang link batay sa `LinkAddr`, at pagpapasyahan ang batch processing, GSO, ECN, at MTU discovery batay sa `LinkCaps`; hindi na kailangang malaman kung ang underlying transport ay UDP, TCP, relay, o memory loopback.

Ang wire format ay ipinapatupad ng [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); ang asynchronous driver ay maaaring ikonekta sa [hio](https://atomgit.com/net3/hio).

## Paggamit at interface

```rust
//! Ipinapakita ang pagbuo at bidirectional na pag-encode at pag-decode ng `LinkAddr` at `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Pagkatapos i-encode, ide-decode ito mula sa parehong buffer; dapat ganap na maibalik ang address.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Kapag iniuugnay ang link, isang beses lang punan ang static na metadata.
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

### `LinkAddr` at `LinkMeta`

Ginagamit ng `LinkAddr` ang isang pare-parehong layout para katawanin ang iba't ibang address ng link: `kind`, `port_hint`, 16-byte na `ip` (ang IPv4 ay iniimbak bilang `::ffff:a.b.c.d`), at `scope_id`; ang fixed-length encoding nito ay `ADDR_WIRE_LEN` bytes.

Ang `unspec(kind)` ay lumilikha ng placeholder address; ang `loopback_v4(port)` ay bumubuo ng IPv4 loopback address na `127.0.0.1` para sa testing at loopback benchmark; ang `from_socket_addr` / `from_tcp_addr` ay bumubuo nito mula sa `SocketAddr`; ang `to_socket_addr` ay nagbabalik lang ng resulta para sa mga address na UDP/TCP; tinutukoy naman ng `is_v4_mapped` kung may IPv4-mapped prefix.

Ang `is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ay tumutukoy kung ang address ay globally routable, na hindi isinasama ang mga private network, CGNAT, Fake-IP, loopback, link-local, at mga address para sa dokumentasyon; ginagamit din ng `mpath-pubip` at `mpath-doh` ang set na ito ng mga pagsusuri.

Ang `LinkMeta` ay isang deskripsyon na hindi na nagbabago pagkatapos iugnay: ang link ID na `id`, uri na `kind`, mga kakayahan na `caps`, maximum na laki ng isang packet na `mtu`, maximum na bilang ng segment para sa GSO na `gso_max_seg`, at lokal na address na `local`.

### Opsyonal na IP encoding/decoding

Ang `encode_opt_ip(ip, w)` / `decode_opt_ip(r)` ay gumagamit ng 1-byte na family marker (`0` / `4` / `6`) kasama ang 4/16-byte na address encoding para sa opsyonal na IPv4/IPv6 endpoint, at maaaring gamitin muli ng `bbb` at `msync` para sa mga control-plane message.

### `LinkKind` at `LinkCaps`

Sinaklaw ng `LinkKind` ang `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory`, at `Custom`; ginagamit ang `is_udp` / `is_tcp` / `is_socket` para sa branching.

Ang `LinkCaps` ay isang `u16` na bitfield ng mga kakayahan:

- `BATCH_SEND` / `BATCH_RECV`: batch na pagpapadala at pagtanggap.
- `GSO` / `GRO`: send-side segmentation offloading at receive-side aggregation.
- `ECN`: maaaring basahin at isulat ang ECN mark.
- `IPV6`: IPv6 link.
- `LOCAL_ONLY`: magagamit lang sa lokal na host.
- `RELIABLE_STREAM`: reliable at ordered na stream carrier; nilalaktawan ang packet-level retransmission at congestion control.
- `MULTIPLEX_RELAY`: relay frame format na may multiplexing.
- `MAY_FRAGMENT`: hindi garantisadong hindi magkakaroon ng fragmentation; nilalaktawan ang MTU discovery sa mas mataas na layer.

### `RxMeta`

Metadata pagkatapos matanggap: `len` para sa bilang ng valid bytes, `src` para sa address ng kabilang dulo, `gso_seg` para sa bilang ng aggregated segment, `ecn` para sa ECN bit, `head` para sa plaintext starting offset, at `buf_idx` para sa slot index. Ang `plain` ay bumubuo ng default na value na walang offloading information.

### `AsyncLink` at `OwnedBuf`

Ang `OwnedBuf` ay isang ownership abstraction para sa pooled buffer: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (nagbabalik ng `false` kung kulang ang capacity), `truncate`, `capacity`, at opsyonal na `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. Naipatupad na ng `Vec<u8>` ang trait na ito.

Ang `AsyncLink<B: OwnedBuf>` ay hindi nakatali sa runtime, at ang mga future na ibinabalik nito ay walang `Send` constraint:

- `meta`: nagbabalik ng `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: pagkatapos magpadala o tumanggap, ibinabalik ang buffer; nagbabalik ng `(result, buf)`.
- `recv_meta_from(buf)`: kasama ang `RxMeta`; ang `recv_meta_bytes` ay direktang tumatanggap sa `BytesMut`; kung hindi suportado ng backend, nagbabalik ito ng `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: non-blocking fast path; ang `None` ay nangangahulugang `WouldBlock` o hindi suportado.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: naglalaan ng headroom, nag-e-encapsulate in-place, at nagpapadala ng buffer na handa nang gamitin.
