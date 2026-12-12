# Lidhje paketojash të dhënash pa runtime

Për shtresën e transmetimit përkufizohet një model lidhjeje i shkëputur nga implementimi i soketeve: `LinkAddr` / `LinkMeta` përshkruajnë adresën, MTU-në dhe aftësitë, ndërsa `AsyncLink` / `OwnedBuf` përshkruajnë dërgimin dhe marrjen asinkrone me kthim të pronësisë.

Inxhi i shumë rrugëve zgjedh lidhjen sipas `LinkAddr` dhe vendos për përpunimin në grupe, GSO, ECN dhe zbulimin e MTU-së sipas `LinkCaps`, pa pasur nevojë të dijë nëse shtresa bazë është UDP, TCP, relai ose qarkullim në memorie.

Formati i linjës implementohet nga [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); drejtuesi asinkron mund të lidhet me [hio](https://atomgit.com/net3/hio).

## Përdorimi dhe ndërfaqet

```rust
//! Demonstron ndërtimin dhe kodimin/dekodimin dypalësh të `LinkAddr` dhe `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Pas kodimit, adresa duhet të rivendoset plotësisht duke dekoduar nga i njëjti tamis
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Gjatë lidhjes së lidhjes, informacioni statik meta plotësohet një herë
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

### `LinkAddr` dhe `LinkMeta`

`LinkAddr` përdor një strukturë të unifikuar për të përfaqësuar adresa të llojeve të ndryshme lidhjeje: `kind`, `port_hint`, 16 baitë `ip` (IPv4 ruhet si `::ffff:a.b.c.d`) dhe `scope_id`; kodimi me gjatësi fikse zë `ADDR_WIRE_LEN` baitë.

`unspec(kind)` gjeneron një adresë vendmbajtëse; `loopback_v4(port)` krijon një adresë lidhjeje IPv4 loopback `127.0.0.1`, për teste dhe matje referuese loopback; `from_socket_addr` / `from_tcp_addr` e ndërtojnë adresën nga një `SocketAddr`; `to_socket_addr` kthen rezultat vetëm për adresa UDP/TCP; `is_v4_mapped` kontrollon nëse ekziston parashtesa e hartimit IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` kontrollojnë nëse adresa është e rrutebleshme globalisht, duke përjashtuar segmentet private, CGNAT-in, Fake-IP-në, loopback-un, lidhjet lokale dhe adresat dokumentuese; `mpath-pubip` dhe `mpath-doh` përdorin të njëjtën logjikë kontrolli.

`LinkMeta` është një përshkrim që nuk ndryshon pas lidhjes: numri i lidhjes `id`, lloji `kind`, aftësitë `caps`, kufiri maksimal i paketës `mtu`, numri maksimal i segmenteve GSO `gso_max_seg` dhe adresa vendore `local`.

### Kodim/dekodim opsional i IP-së

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` përdorin një shenjë familjeje 1-bajtëshe (`0` / `4` / `6`) + 4/16 baitë për të koduar opsionalisht skaje IPv4/IPv6, duke u përdorur nga `bbb` dhe `msync` për paketat e planit të kontrollit.

### `LinkKind` dhe `LinkCaps`

`LinkKind` mbulon `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` dhe `Custom`; `is_udp` / `is_tcp` / `is_socket` përdoren për degëzim.

`LinkCaps` është një fushë `u16` me bitë të aftësive:

- `BATCH_SEND` / `BATCH_RECV`: dërgim dhe marrje në grupe.
- `GSO` / `GRO`: çngarkesa e segmentimit për dërgim dhe bashkim për marrje.
- `ECN`: mundësi për të lexuar dhe shkruar shenjat ECN.
- `IPV6`: lidhje IPv6.
- `LOCAL_ONLY`: e disponueshme vetëm në lokal.
- `RELIABLE_STREAM`: transportues i rrjedhës së besueshme dhe të renditur, duke anashkaluar ripërsëritjen në nivel pakete dhe kontrollin e ngarkesës.
- `MULTIPLEX_RELAY`: format i kuadrove të multipleksuara në relai.
- `MAY_FRAGMENT`: fragmentimi nuk mund të garantohet; anashkalohet zbulimi i MTU-së drejt shtresave të sipërme.

### `RxMeta`

Meta-informacioni i përfundimit të marrjes: `len` për baitët e vlefshëm, `src` për adresën e skajit të kundërt, `gso_seg` për numrin e segmenteve të bashkuara, `ecn` për bitët ECN, `head` për zhvendosjen fillestare të tekstit të thjeshtë dhe `buf_idx` për indeksin e slotit. `plain` krijon vlerën parazgjedhëse pa informacione çngarkese.

### `AsyncLink` dhe `OwnedBuf`

`OwnedBuf` është një abstraksion pronësie për tamise të përdorura nga një fond: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (kthen `false` kur kapaciteti nuk mjafton), `truncate`, `capacity`, si edhe opsionalisht `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` e implementon tashmë këtë veçori.

`AsyncLink<B: OwnedBuf>` nuk lidhet me ekzekutimin dhe future-ja e kthyer nuk ka kufizimin `Send`:

- `meta`: kthen `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: pas dërgimit ose marrjes, tamisi kthehet; kthen `(rezultati, buf)`.
- `recv_meta_from(buf)`: merr bashkë `RxMeta`; `recv_meta_bytes` i merr drejtpërdrejt në `BytesMut`; backend-et që nuk e mbështesin kthejnë `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: rrugë të shpejta pa bllokim; `None` tregon `WouldBlock` ose mungesë mbështetjeje.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: rezervon hapësirë paraprake, paketim në vend dhe dërgim i tamiseve të përgatitura.
