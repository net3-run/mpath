# Datu ziņojumu kanāls bez izpildes vides

Transporta slānim tiek definēts kanāla modelis, kas atdalīts no ligzdas implementācijas: `LinkAddr` / `LinkMeta` apraksta adresi, MTU un iespējas, savukārt `AsyncLink` / `OwnedBuf` apraksta asinhronu sūtīšanu un saņemšanu ar īpašumtiesību nodošanu.

Daudzceļu dzinējs izvēlas kanālu pēc `LinkAddr` un, pamatojoties uz `LinkCaps`, nosaka apstrādi pa partijām, GSO, ECN un MTU izpēti; tam nav jāzina, vai apakšējais slānis izmanto UDP, TCP, relāciju vai atmiņas atgriezenisko saiti.

Vadu formātu realizē [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); asinhrono draiveri var pieslēgt [hio](https://atomgit.com/net3/hio).

## Izmantošana un saskarnes

```rust
//! Demonstrē `LinkAddr` un `LinkMeta` konstruēšanu, kā arī kodēšanu un dekodēšanu abos virzienos.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Pēc kodēšanas, dekodējot no tā paša bufera, adresei jābūt pilnībā atjaunotai.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Pievienojot kanālu, vienā reizē norāda statiskos metadatus.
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

### `LinkAddr` un `LinkMeta`

`LinkAddr` ar vienotu izkārtojumu reprezentē dažādu veidu kanāla adreses: `kind`, `port_hint`, 16 baitu `ip` (IPv4 tiek glabāts kā `::ffff:a.b.c.d`) un `scope_id`; fiksēta garuma kodējums aizņem `ADDR_WIRE_LEN` baitu.

`unspec(kind)` ģenerē aizstājējadreses; `loopback_v4(port)` konstruē IPv4 atgriezeniskās saites adresi `127.0.0.1` testēšanai un atgriezeniskās saites etaloniem; `from_socket_addr` / `from_tcp_addr` konstruē adresi no `SocketAddr`; `to_socket_addr` atgriež rezultātu tikai UDP/TCP adresēm; `is_v4_mapped` nosaka, vai ir IPv4 kartēšanas prefikss.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` nosaka, vai adrese ir globāli maršrutējama, izslēdzot privātos tīkla segmentus, CGNAT, Fake-IP, atgriezeniskās saites, lokālā kanāla un dokumentācijas adreses; `mpath-pubip` un `mpath-doh` atkārtoti izmanto šo pašu pārbaudi.

`LinkMeta` ir apraksts, kas pēc pievienošanas vairs nemainās: kanāla numurs `id`, veids `kind`, iespējas `caps`, maksimālais viena paketes lielums `mtu`, maksimālais GSO segmentu skaits `gso_max_seg` un lokālā adrese `local`.

### Pēc izvēles IP kodēšana un dekodēšana

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` izmanto 1 baita saimes marķieri (`0` / `4` / `6`) plus 4/16 baitu adresi, lai kodētu pēc izvēles IPv4/IPv6 galapunktus, ko atkārtoti izmanto `bbb` un `msync` vadības līmeņa ziņojumi.

### `LinkKind` un `LinkCaps`

`LinkKind` aptver `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` un `Custom`; `is_udp` / `is_tcp` / `is_socket` izmanto zarošanai.

`LinkCaps` ir `u16` iespēju biti:

- `BATCH_SEND` / `BATCH_RECV`: sūtīšana un saņemšana pa partijām.
- `GSO` / `GRO`: sūtīšanas segmentu atslodze un saņemšanas apvienošana.
- `ECN`: iespēja lasīt un rakstīt ECN marķierus.
- `IPV6`: IPv6 kanāls.
- `LOCAL_ONLY`: pieejams tikai lokāli.
- `RELIABLE_STREAM`: uzticams un secīgs plūsmas nesējs; izlaiž pakāpju pārsūtīšanu un noslodzes kontroli.
- `MULTIPLEX_RELAY`: relācijas multiplexēšanas kadru formāts.
- `MAY_FRAGMENT`: fragmentāciju nevar garantēt; izlaiž MTU izpēti augstākos slāņos.

### `RxMeta`

Saņemšanas pabeigšanas metadati: `len` — derīgo baitu skaits, `src` — pretējās puses adrese, `gso_seg` — apvienoto segmentu skaits, `ecn` — ECN biti, `head` — nešifrētās daļas sākuma nobīde un `buf_idx` — slota indekss. `plain` konstruē noklusējuma vērtību bez atslodzes informācijas.

### `AsyncLink` un `OwnedBuf`

`OwnedBuf` ir īpašumtiesību abstrakcija pār pulētiem buferiem: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (atgriež `false`, ja nepietiek vietas), `truncate`, `capacity`, kā arī pēc izvēles `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` jau realizē šo saskarni.

`AsyncLink<B: OwnedBuf>` nesaista izpildes vidi, un atgrieztajiem future objektiem nav `Send` ierobežojuma:

- `meta`: atgriež `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: pēc sūtīšanas vai saņemšanas atdod buferi un atgriež `(rezultāts, buf)`.
- `recv_meta_from(buf)`: saņem kopā ar `RxMeta`; `recv_meta_bytes` saņem datus tieši `BytesMut` buferī; neatbalstītiem beigu punktiem atgriež `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: nebloķējoši ātrie ceļi; `None` norāda uz `WouldBlock` vai neatbalstu.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: rezervē galvas daļu, iekapsulē buferi vietā un nosūta jau sagatavoto buferi.
