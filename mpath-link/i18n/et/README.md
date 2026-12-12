# Jooksust sõltumatu paketkanal

Defineerib transpordikihi jaoks soketi teostusest eraldatud kanalimudeli: `LinkAddr` / `LinkMeta` kirjeldavad aadressi, MTU-d ja võimeid, `AsyncLink` / `OwnedBuf` aga omandiõiguse tagastamisele tuginevat asünkroonset saatmist ja vastuvõtmist.

Mitmerajamootor valib kanali `LinkAddr` järgi ning otsustab partiiühenduse, GSO, ECN-i ja MTU tuvastamise üle `LinkCaps` põhjal, ilma et peaks teadma, kas aluskiht on UDP, TCP, relai või mälusilmus.

Jooneformaadi teostab [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); asünkroonse draiverina saab kasutada [hio](https://atomgit.com/net3/hio).

## Kasutamine ja liidesed

```rust
//! Näitab `LinkAddr`i ja `LinkMeta` loomist ning nende edasi- ja tagasikodeerimist.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Pärast kodeerimist dekodeeritakse andmed samast puhverist; aadress peaks täielikult taastuma.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Kanali sidumisel täidetakse staatilised metaandmed korraga.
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

### `LinkAddr` ja `LinkMeta`

`LinkAddr` esindab erinevaid kanaliaadresse ühtse paigutusega: `kind`, `port_hint`, 16-baidine `ip` (IPv4 salvestatakse kujul `::ffff:a.b.c.d`) ja `scope_id`; fikseeritud pikkusega kodeering hõlmab `ADDR_WIRE_LEN` baiti.

`unspec(kind)` loob hoidlakuju aadressi; `loopback_v4(port)` loob `127.0.0.1` IPv4-silmuskanali aadressi testimiseks ja silmusebaasjoonte jaoks; `from_socket_addr` / `from_tcp_addr` loovad aadressi `SocketAddr` põhjal; `to_socket_addr` tagastab tulemuse ainult UDP- või TCP-aadresside korral; `is_v4_mapped` määrab, kas aadressil on IPv4-mappingu eesliide.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` määravad, kas aadress on ülemaailmselt marsruuditav, jättes välja eravõrgud, CGNAT-i, Fake-IP-i, silmus-, link-lokaalsed ja dokumendiaadressid; `mpath-pubip` ja `mpath-doh` kasutavad sama kontrolli.

`LinkMeta` on pärast sidumist muutumatu kirjeldus: kanali ID `id`, tüüp `kind`, võimed `caps`, ühe paketi maksimaalne suurus `mtu`, GSO maksimaalne segmentide arv `gso_max_seg` ja kohalik aadress `local`.

### Valikuline IP-kodeering

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` kasutavad 1-baidist perekonnatähist (`0` / `4` / `6`) koos 4/16-baidise aadressiga, et kodeerida valikulisi IPv4/IPv6-punkte; seda kasutavad `bbb` ja `msync` juhtimispinna sõnumites.

### `LinkKind` ja `LinkCaps`

`LinkKind` hõlmab `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` ja `Custom`; harude valimiseks kasutatakse `is_udp` / `is_tcp` / `is_socket`.

`LinkCaps` on `u16` võimete bittmask:

- `BATCH_SEND` / `BATCH_RECV`: partiiühenduse saatmine ja vastuvõtmine.
- `GSO` / `GRO`: saatmise segmenteerimisvabastus ja vastuvõtmise agregeerimine.
- `ECN`: ECN-i märkide lugemine ja kirjutamine.
- `IPV6`: IPv6-kanal.
- `LOCAL_ONLY`: saadaval ainult kohalikus masinas.
- `RELIABLE_STREAM`: usaldusväärne järjestatud voog, mis jätab pakettitaseme uuesti saatmise ja ülekoormuskontrolli vahele.
- `MULTIPLEX_RELAY`: relaikaudne multiplexitud raamivormaat.
- `MAY_FRAGMENT`: fragmenteerimise vältimist ei saa tagada, mistõttu ülespoole suunatud MTU tuvastamine jäetakse vahele.

### `RxMeta`

Vastuvõtmise lõppu metaandmed: `len` kehtivate baitide arv, `src` vastaspoole aadress, `gso_seg` agregeeritud segmentide arv, `ecn` ECN-i bitid, `head` teksti alguse nihe ja `buf_idx` pesa indeks. `plain` loob vaikimisi väärtuse ilma offloadi andmeteta.

### `AsyncLink` ja `OwnedBuf`

`OwnedBuf` on puhvripaagi omandiõiguse abstraktsioon: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (tagastab `false`, kui mahtuvus ei ole piisav), `truncate`, `capacity` ning valikulised `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` on sellele omadusele rakenduse saanud.

`AsyncLink<B: OwnedBuf>` ei seostu käitusajaga ning tagastatud tulevikul puudub `Send`-piirang:

- `meta`: tagastab `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: pärast saatmist või vastuvõtmist tagastatakse puhver ning tulemuseks on `(tulemus, buf)`.
- `recv_meta_from(buf)`: tagastab koos `RxMeta`-ga; `recv_meta_bytes` võtab andmed otse `BytesMut`-i, toetamata taustkihtide korral tagastab `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: mittetõkestav kiirtee, `None` tähendab `WouldBlock`-i või toetamatust.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: broneerib eesruumi, pakendab kohapeal ja saadab ettevalmistatud puhvri.
