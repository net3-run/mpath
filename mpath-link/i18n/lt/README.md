# Duomenų telegrams grandinė be vykdomojo laiko

Transporto sluoksniui apibrėžiama nuo soketų įgyvendinimo atskirta grandinės modelio versija: `LinkAddr` / `LinkMeta` apibūdina adresą, MTU ir galimybes, o `AsyncLink` / `OwnedBuf` – asinchroninį siuntimą bei priėmimą, kai nuosavybė grąžinama gavėjui.

Daugialygis variklis pagal `LinkAddr` pasirenka grandinę, o pagal `LinkCaps` nusprendžia, ar taikyti partinį apdorojimą, GSO, ECN ir MTU zondavimą; jam nereikia žinoti, ar apatiniame lygmenyje naudojamas UDP, TCP, relė ar atminties kilpa.

Eilutės formatą įgyvendina [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); asinchroninis tvarkiklis gali būti prijungtas prie [hio](https://atomgit.com/net3/hio).

## Naudojimas ir sąsajos

```rust
//! Pavyzdys, kaip sukonstruoti ir abiem kryptimis koduoti bei dekoduoti `LinkAddr` ir `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Kodavus ir dekodavus iš to paties buferio adresas turėtų būti visiškai atkurtas
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Siejant grandinę statinę metainformacija užpildoma vienu kartu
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

### `LinkAddr` ir `LinkMeta`

`LinkAddr` vieningu formatu atvaizduoja įvairių grandinių adresus: `kind`, `port_hint`, 16 baitų `ip` (IPv4 saugomas kaip `::ffff:a.b.c.d`) ir `scope_id`; fiksuoto ilgio kodavimas užima `ADDR_WIRE_LEN` baitų.

`unspec(kind)` sukuria vietą rezervuojantį adresą; `loopback_v4(port)` sukuria IPv4 atgalinės kilpos adresą `127.0.0.1`, skirtą testavimui ir atgalinės kilpos etaloniniams matavimams; `from_socket_addr` / `from_tcp_addr` sukuria adresą iš `SocketAddr`; `to_socket_addr` rezultatą grąžina tik UDP/TCP adresams; `is_v4_mapped` patikrina, ar naudojamas IPv4 atvaizdavimo priešdėlis.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` patikrina, ar adresas viešai maršrutizuojamas, atmesdami privačius tinklus, CGNAT, Fake-IP, atgalinės kilpos, grandinės lygio ir dokumentacijos adresus; `mpath-pubip` ir `mpath-doh` naudoja tą pačią patikrą.

`LinkMeta` – tai susiejus nebesikeičiantis aprašymas: grandinės numeris `id`, tipas `kind`, galimybės `caps`, didžiausias vieno paketo dydis `mtu`, didžiausias GSO segmentų skaičius `gso_max_seg` ir vietinis adresas `local`.

### Pasirenkamasis IP kodavimas ir dekodavimas

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` pasirenkamu būdu koduoja IPv4/IPv6 galinius taškus, naudodami 1 baito šeimos žymą (`0` / `4` / `6`) ir 4/16 baitų adresą; tai gali būti pakartotinai panaudota `bbb` ir `msync` valdymo srities pranešimuose.

### `LinkKind` ir `LinkCaps`

`LinkKind` apima `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` ir `Custom`; `is_udp` / `is_tcp` / `is_socket` naudojami šakojimui.

`LinkCaps` yra `u16` galimybių bitų laukas:

- `BATCH_SEND` / `BATCH_RECV`: partinis siuntimas ir priėmimas.
- `GSO` / `GRO`: siuntimo segmentavimo atleidimas ir priėmimo sujungimas.
- `ECN`: galima skaityti ir rašyti ECN žymas.
- `IPV6`: IPv6 grandinė.
- `LOCAL_ONLY`: prieinama tik lokaliai.
- `RELIABLE_STREAM`: patikamas, tvarkingas srauto nešėjas; praleidžiamas paketo lygio perdavimas iš naujo ir spūsties kontrolė.
- `MULTIPLEX_RELAY`: relės multiplexavimo kadrų formatas.
- `MAY_FRAGMENT`: negalima garantuoti, kad fragmentavimas nebus reikalingas; praleidžiamas MTU zondavimas aukštesniais lygiais.

### `RxMeta`

Baigto priėmimo metainformacija: `len` – veiksmingų baitų skaičius, `src` – priešingo galo adresas, `gso_seg` – sujungtų segmentų skaičius, `ecn` – ECN bitai, `head` – nešifruotų duomenų pradžios poslinkis ir `buf_idx` – lizdo indeksas. `plain` sukuria numatytąją vertę be atleidimo informacijos.

### `AsyncLink` ir `OwnedBuf`

`OwnedBuf` – tai buferių baseino nuosavybės abstrakcija: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (jei trūksta vietos, grąžina `false`), `truncate`, `capacity`, taip pat pasirenkami `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` jau įgyvendina šią savybę.

`AsyncLink<B: OwnedBuf>` nesusieja su vykdomuoju laiku, todėl grąžinamas future neturi `Send` apribojimo:

- `meta`: grąžina `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: po siuntimo ar priėmimo grąžina buferį ir grąžina `(rezultatas, buf)`.
- `recv_meta_from(buf)`: priima kartu su `RxMeta`; `recv_meta_bytes` priima duomenis tiesiai į `BytesMut`, o nepalaikomi galiniai įrenginiai grąžina `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: neblokuojami greitieji keliai; `None` reiškia `WouldBlock` arba nepalaikymą.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: rezervuoja vietą antraštei, įformina duomenis vietoje ir siunčia paruoštą buferį.
