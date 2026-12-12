# Spojení bez běhových datagramových dat

Pro transportní vrstvu definuje model spojení oddělený od implementace soketů: `LinkAddr` / `LinkMeta` popisují adresu, MTU a schopnosti, `AsyncLink` / `OwnedBuf` popisují asynchronní příjem a odesílání s předáním vlastnictví.

Motor pro více cest vybírá spojení podle `LinkAddr` a na základě `LinkCaps` rozhoduje o dávkování, GSO, ECN a sondování MTU; nemusí znát, zda je podkladové spojení UDP, TCP, relé nebo paměťový smyčkový kanál.

Formát linky je implementován pomocí [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); asynchronní ovladač lze propojit s [hio](https://atomgit.com/net3/hio).

## Použití a rozhraní

```rust
//! Ukázka vytvoření a obousměrného kódování a dekódování `LinkAddr` a `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Po zakódování se dekoduje ze stejného bufferu; adresa by měla být obnovena beze zbytku
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Při navázání spojení se statické metainformace vyplní jednorázově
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

`LinkAddr` používá jednotné uspořádání k reprezentaci různých adres spojení: `kind`, `port_hint`, 16 bajtů `ip` (IPv4 je uloženo jako `::ffff:a.b.c.d`) a `scope_id`; kódování pevné délky činí `ADDR_WIRE_LEN` bajtů.

`unspec(kind)` vytváří zástupnou adresu; `loopback_v4(port)` konstruuje IPv4 smyčkovou adresu `127.0.0.1` pro testování a smyčkové benchmarky; `from_socket_addr` / `from_tcp_addr` vytváří adresu ze `SocketAddr`; `to_socket_addr` vrací výsledek pouze pro adresy UDP/TCP; `is_v4_mapped` určuje, zda je přítomná předpona mapování IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` určují, zda je adresa globálně směrovatelná, přičemž vylučují privátní sítě, CGNAT, Fake-IP, smyčkové, linkově místní a dokumentační adresy; `mpath-pubip` a `mpath-doh` tento soubor kontrol využívají.

`LinkMeta` je popis, který se po navázání již nemění: identifikátor spojení `id`, typ `kind`, schopnosti `caps`, maximální velikost jednoho paketu `mtu`, maximální počet segmentů GSO `gso_max_seg` a místní adresa `local`.

### Volitelné kódování a dekódování IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` používají 1bajtovou značku rodiny (`0` / `4` / `6`) + 4/16 bajtů adresy k kódování volitelných koncových bodů IPv4/IPv6; slouží k opětovnému využití řídicích zpráv `bbb` a `msync`.

### `LinkKind` a `LinkCaps`

`LinkKind` zahrnuje `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` a `Custom`; `is_udp` / `is_tcp` / `is_socket` slouží k rozvětvení.

`LinkCaps` je 16bitové pole schopností typu `u16`:

- `BATCH_SEND` / `BATCH_RECV`: dávkové odesílání a příjem.
- `GSO` / `GRO`: offloading segmentace při odesílání a agregace při příjmu.
- `ECN`: možnost čtení a zápisu značek ECN.
- `IPV6`: spojení IPv6.
- `LOCAL_ONLY`: dostupné pouze lokálně.
- `RELIABLE_STREAM`: spolehlivý a seřazený tokový nosič, který přeskočí obnovování na úrovni paketů a řízení přetížení.
- `MULTIPLEX_RELAY`: formát rámce pro relé s multiplexem.
- `MAY_FRAGMENT`: nelze zaručit, že nedojde k fragmentaci; přeskočí se sondování MTU směrem nahoru.

### `RxMeta`

Metainformace o dokončení příjmu: `len` počet platných bajtů, `src` adresa protistrany, `gso_seg` počet agregovaných segmentů, `ecn` bit ECN, `head` posun začátku nezašifrovaných dat a `buf_idx` index slotu. `plain` vytváří výchozí hodnotu bez informací o offloadingu.

### `AsyncLink` a `OwnedBuf`

`OwnedBuf` je abstrakce vlastnictví nad poolovaným bufferem: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (vrací `false`, pokud není dostatek kapacity), `truncate`, `capacity` a volitelně `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` již tento trait implementuje.

`AsyncLink<B: OwnedBuf>` neváže běhový čas a vrácené future nemají omezení `Send`:

- `meta`: vrací `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: po odeslání či přijetí vrátí buffer; výsledek je `(výsledek, buf)`.
- `recv_meta_from(buf)`: přijímá spolu s `RxMeta`; `recv_meta_bytes` přijímá data přímo do `BytesMut`, nepodporované back-endy vracejí `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: neblokovací rychlé cesty; `None` znamená `WouldBlock` nebo nepodporovanou operaci.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: rezervace hlavičky, balení na místě a odeslání již připraveného bufferu.
