# Kanál dátových gramov bez času spustenia

Pre transportnú vrstvu definuje model kanála oddelený od implementácie soketu: `LinkAddr` / `LinkMeta` opisujú adresu, MTU a schopnosti, `AsyncLink` / `OwnedBuf` opisujú asynchrónne odosielanie a prijímanie s prenosom vlastníctva.

Motor viacerých ciest vyberá kanál podľa `LinkAddr` a na základe `LinkCaps` rozhoduje o dávkovaní, GSO, ECN a zisťovaní MTU; nepotrebuje vedieť, či je podkladovým protokolom UDP, TCP, relé alebo pamäťová slučka.

Dátový formát implementuje [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); asynchrónny ovládač možno prepojiť s [hio](https://atomgit.com/net3/hio).

## Použitie a rozhrania

```rust
//! Ukážka vytvorenia a obojsmerného kódovania a dekódovania `LinkAddr` a `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Po zakódovaní sa z rovnakého vyrovnávacieho priestoru dekoduje, adresa sa má úplne obnoviť.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Pri viazaní kanála sa statické metadáta vyplnia jednorazovo.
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

### `LinkAddr` a `LinkMeta`

`LinkAddr` používa jednotné usporiadanie na reprezentáciu rôznych adries kanálov: `kind`, `port_hint`, 16-bajtovú `ip` (IPv4 sa ukladá ako `::ffff:a.b.c.d`) a `scope_id`; pevne dĺžkové kódovanie má `ADDR_WIRE_LEN` bajtov.

`unspec(kind)` vytvorí zástupnú adresu; `loopback_v4(port)` vytvorí IPv4 slučkovú adresu `127.0.0.1` určenú na testovanie a slučkové benchmarky; `from_socket_addr` / `from_tcp_addr` vytvárajú adresu z `SocketAddr`; `to_socket_addr` vráti výsledok iba pre adresy UDP/TCP; `is_v4_mapped` určuje prítomnosť predpony mapovania IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` určujú, či je adresa globálne smerovateľná, pričom vylučujú súkromné siete, CGNAT, Fake-IP, slučkové, link-local a dokumentačné adresy; `mpath-pubip` a `mpath-doh` opätovne využívajú tento mechanizmus.

`LinkMeta` je popis, ktorý sa po naviazaní už nemení: identifikátor kanála `id`, typ `kind`, schopnosti `caps`, horná hranica veľkosti jedného balíka `mtu`, maximálny počet segmentov GSO `gso_max_seg` a lokálna adresa `local`.

### Voliteľné kódovanie a dekódovanie IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` používajú 1-bajtovú značku rodiny (`0` / `4` / `6`) spolu s 4/16-bajtovým kódovaním adresy na voliteľnú reprezentáciu koncových bodov IPv4/IPv6; slúžia na opätovné využitie v riadiacich správach `bbb` a `msync`.

### `LinkKind` a `LinkCaps`

`LinkKind` zahŕňa `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` a `Custom`; `is_udp` / `is_tcp` / `is_socket` sa používajú na vetvenie.

`LinkCaps` predstavuje 16-bitové pole schopností:

- `BATCH_SEND` / `BATCH_RECV`: Dávkové odosielanie a prijímanie.
- `GSO` / `GRO`: Odľahčenie segmentácie pri odosielaní a agregácia pri prijímaní.
- `ECN`: Možnosť čítať a zapisovať označenia ECN.
- `IPV6`: Kanál IPv6.
- `LOCAL_ONLY`: Dostupný iba lokálne.
- `RELIABLE_STREAM`: Spoľahlivý a usporiadaný tokový nosič, preskočí obnovovanie na úrovni balíkov a riadenie preťaženia.
- `MULTIPLEX_RELAY`: Formát rámikov s multipleksovaným relé.
- `MAY_FRAGMENT`: Nemožno zaručiť, že nedôjde k fragmentácii; preskočí sa vyššie zisťovanie MTU.

### `RxMeta`

Metadáta dokončenia prijímania: `len` počet platných bajtov, `src` adresa odosielateľa, `gso_seg` počet agregovaných segmentov, `ecn` bity ECN, `head` posun začiatku nezašifrovaných dát a `buf_idx` index slotu. `plain` vytvorí predvolenú hodnotu bez informácií o odľahčení.

### `AsyncLink` a `OwnedBuf`

`OwnedBuf` je abstrakcia vlastníctva pre vyrovnávací priestor z pulu: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (vráti `false`, ak nie je dostatok kapacity), `truncate`, `capacity` a voliteľné `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` túto vlastnosť už implementuje.

`AsyncLink<B: OwnedBuf>` neviaže čas spustenia a vrátené future nemajú obmedzenie `Send`:

- `meta`: Vráti `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: Po odoslaní alebo prijatí vráti vyrovnávací priestor a vráti `(výsledok, buf)`.
- `recv_meta_from(buf)`: Prijíma spolu s `RxMeta`; `recv_meta_bytes` prijíma údaje priamo do `BytesMut`, nepodporované backendy vrátia `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: Neblokovacie rýchle cesty; `None` označuje `WouldBlock` alebo nepodporovanú operáciu.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: Rezervácia hlavičky, balenie na mieste a odoslanie už pripraveného vyrovnávacieho priestoru.
