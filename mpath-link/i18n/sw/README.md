# Link ya datagram bila runtime

Inajenga modeli ya link iliyokatizwa kutoka kwa utekelezaji wa soketi kwa tabaka la usafirishaji: `LinkAddr` / `LinkMeta` hufafanua mwelekeo, MTU na uwezo, `AsyncLink` / `OwnedBuf` hufafanua mzunguko wa kurudisha haki za umiliki wa usafirishaji na upokezi wa async.

Engine ya njia nyingi inachagua link kulingana na `LinkAddr`, inataamata batch processing, GSO, ECN na uchunguzi wa MTU kulingana na `LinkCaps`, halihitaji kujua chini ni UDP, TCP, relay au memory loopback.

Muundo wa mstari umejengwa na [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); driver ya async inaweza kuunganishwa na [hio](https://atomgit.com/net3/hio).

## Matumizi na Interface

```rust
//! Inaonyesha jinsi ya kujenga na kufafanua/kuondoa (round-trip) `LinkAddr` na `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Baada ya kufafanua, kufichua kutoka kwenye buffer ile ile, mwelekeo unapaswa kurejeshwa kikamilifu
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Anapoufunga link, jaza metadata ya static kwa mara moja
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

### `LinkAddr` na `LinkMeta`

`LinkAddr` hutumia mpangilio wa kufanana kuonyesha aina mbalimbali za mwelekeo wa link: `kind`, `port_hint`, `ip` ya baiti 16 (IPv4 hufihirishwa kama `::ffff:a.b.c.d`) na `scope_id`, ufafanuzi wa urefu maalum ni `ADDR_WIRE_LEN` baiti.

`unspec(kind)` hutengeneza mwelekeo wa kitukio; `loopback_v4(port)` hujenga mwelekeo wa link ya loopback ya IPv4 wa `127.0.0.1`, kwa ajili ya majaribio na loopback benchmark; `from_socket_addr` / `from_tcp_addr` hujenga kutoka `SocketAddr`; `to_socket_addr` hurudisha matokeo kwa mwelekeo wa UDP/TCP pekee; `is_v4_mapped` huchambua prefix ya usakinishaji wa IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` huchambua kama mwelekeo unafika duniani kote, kizuio ni sehemu za mtandao binafsi, CGNAT, Fake-IP, loopback, link-local na mwelekeo ya maelezo; `mpath-pubip` na `mpath-doh` hurejea kutumia mchakato huu wa uchambuzi.

`LinkMeta` ni mfano ambao haubadiliki baada ya ufungaji: namba ya link `id`, aina `kind`, uwezo `caps`, mpaka wa packet moja `mtu`, idadi ya sehemu kubwa za GSO `gso_max_seg` na mwelekeo wa ndani `local`.

### Ufafanuzi na Uondofafanuzi wa IP wa Kuchagili

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` hutumia alama ya familia ya baiti 1 (`0` / `4` / `6`) + mwelekeo wa baiti 4/16 kufafanua upau wa IPv4/IPv6 wa kuchagili, kwa ajili ya kurejea kutumia katika ujumbe wa control plane ya `bbb` na `msync`.

### `LinkKind` na `LinkCaps`

`LinkKind` inajumuisha `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` na `Custom`; `is_udp` / `is_tcp` / `is_socket` hutumika kwa mizingo.

`LinkCaps` ni biti za uwezo za `u16`:

- `BATCH_SEND` / `BATCH_RECV`: usafirishaji na upokezi wa seti.
- `GSO` / `GRO`: uhamisho wa usajili wa usafirishaji na ukusanyaji wa upokezi.
- `ECN`: ishara za ECN zinazoweza kusomwa na kuandikwa.
- `IPV6`: link ya IPv6.
- `LOCAL_ONLY`: inatumika kwenye komuta hii tu.
- `RELIABLE_STREAM`: ufanikizaji wa mtiririko wenye utoshelele, kipita ukurudishaji kwa kiwango cha packet na usimamizi wa mkusanyiko.
- `MULTIPLEX_RELAY`: muundo wa fremu ya relay multiplex.
- `MAY_FRAGMENT`: kutotoagewa halihakikishwi, kipita uchunguzi wa MTU wa juu.

### `RxMeta`

Metadata ya ukamilishaji wa upokezi: `len` idadi ya baiti zenye maana, `src` mwelekeo wa upande mwingine, `gso_seg` idadi ya sehemu zilizokusanywa, `ecn` biti za ECN, `head` mabadiliko ya mwanzo ya maandishi huru na `buf_idx` kiashiria cha slot. `plain` hujenga thamani ya msingi bila taarifa za offload.

### `AsyncLink` na `OwnedBuf`

`OwnedBuf` ni ufafanuzi wa haki za umiliki za buffer ya pool: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ikiwa uwezo haufikii hurudisha `false`), `truncate`, `capacity`, pamoja na ya kuchagili `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` imethiba trait hii.

`AsyncLink<B: OwnedBuf>` haifungi runtime, future inayoondoka haina kikomo cha `Send`:

- `meta`: hurudisha `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: baada ya usafirishaji na upokezi buffer inarejeshwa, hurudisha `(matokeo, buf)`.
- `recv_meta_from(buf)`: pamoja na `RxMeta`; `recv_meta_bytes` inakamua moja kwa moja `BytesMut`, backend isiyokubali hurudisha `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: njia ya haraka isiyo ya kubandikizwa, `None` inamaanisha `WouldBlock` au isiyokubali.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: mahali lililotengenezwa kwa header, ufichuli mahali pali na kumsafirisha buffer iliyoandaliwa.
