# Ilman ajonaikaista datagrammilinkkiä

Määritellään kuljetuskerrokselle sokettiimplementaatiosta irrallinen linkkimalli: `LinkAddr` / `LinkMeta` kuvaavat osoitetta, MTU:ta ja kyvykkyyksiä, `AsyncLink` / `OwnedBuf` kuvaavat omistuksen palauttavaa epäsynkronista lähetystä ja vastaanottoa.

Monireitimoottori valitsee linkin `LinkAddr`-tietojen perusteella ja päättää `LinkCaps`-tietojen perusteella erittelyn, GSO:n, ECN:n ja MTU-tunnistuksen. Sen ei tarvitse tietää, onko alustana UDP, TCP, välitys vai muistisilmukka.

Kaavoitus toteutetaan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-kirjastolla; epäsynkroninen ohjaus voidaan liittää [hio](https://atomgit.com/net3/hio)-kirjastoon.

## Käyttö ja rajapinnat

```rust
//! Esitellään `LinkAddr`- ja `LinkMeta`-tietorakenteiden rakentaminen sekä niiden koodaaminen ja dekoodaaminen edestakaisin.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Kun data koodataan ja dekoodataan samasta puskurista, osoitteen tulee palautua täysin ennalleen
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Linkkiin sitoutuessa staattiset metatiedot määritetään yhdellä kertaa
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

`LinkAddr` esittää erilaisia linkkiosoitteita yhtenäisellä kaavalla: `kind`, `port_hint`, 16 tavun `ip` (IPv4 tallennetaan muodossa `::ffff:a.b.c.d`) sekä `scope_id`; kiinteäpituinen koodaus vie `ADDR_WIRE_LEN` tavua.

`unspec(kind)` luo paikanvarausosoitteen; `loopback_v4(port)` luo `127.0.0.1` IPv4-silmukkaosoitteen testaukseen ja silmukkavertailuihin; `from_socket_addr` / `from_tcp_addr` muodostavat osoitteen `SocketAddr`-tietorakenteesta; `to_socket_addr` palauttaa tuloksen vain UDP- ja TCP-osoitteille; `is_v4_mapped` tarkistaa IPv4-mappausprefiksi.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` tarkistavat, onko osoite globaalisti reititettävä, ja suljevat pois yksityiset verkkoalueet, CGNAT:n, Fake-IP:t, silmukkat, linkkilokaalit ja dokumentaatioosoitteet; `mpath-pubip` ja `mpath-doh` käyttävät samaa tarkistuslogiikkaa.

`LinkMeta` on sitoutumisen jälkeen muuttumaton kuvaus: linkin tunnus `id`, tyyppi `kind`, kyvykkyydet `caps`, paketin enimmäiskoko `mtu`, GSO:n enimmäispätkien määrä `gso_max_seg` sekä paikallinen osoite `local`.

### Valinnainen IP-koodaus ja -dekoodaus

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` koodaa valinnaisen IPv4-/IPv6-päätepisteen yhden tavun perhetunnusella (`0` / `4` / `6`) ja 4/16 tavun osoitteella; tätä käytetään `bbb`- ja `msync`-ohjausviestien toistokäytössä.

### `LinkKind` ja `LinkCaps`

`LinkKind` kattaa `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` ja `Custom`; `is_udp` / `is_tcp` / `is_socket` käytetään haarauttamiseen.

`LinkCaps` on `u16`-kyvykkyysbitit:

- `BATCH_SEND` / `BATCH_RECV`: erittelylähetys ja -vastaanotto.
- `GSO` / `GRO`: lähetyksen pätkinnän offload ja vastaanoton yhteys.
- `ECN`: ECN-merkintöjen lukeminen ja kirjoittaminen.
- `IPV6`: IPv6-linkki.
- `LOCAL_ONLY`: käytettävissä vain paikallisella koneella.
- `RELIABLE_STREAM`: luotettava, järjestyksessä kulkeva virtaväli, joka ohittaa pakettikohtaisen uudelleenlähetyksen ja ruuhkavalvonnan.
- `MULTIPLEX_RELAY`: välityksen multipleksoitu kehyskaava.
- `MAY_FRAGMENT`: fragmentointivälistä ei voida taata, joten ylöspäin suuntautuvaa MTU-tunnistusta ohitetaan.

### `RxMeta`

Vastaanoton valmistumisen metatiedot: `len` (voimassa olevien tavujen määrä), `src` (lähettäjän osoite), `gso_seg` (yhteisen pätkien määrä), `ecn` (ECN-bitit), `head` (selkokoodatun datan aloituspaikka) ja `buf_idx` (puskurisilon indeksi). `plain` luo oletusarvon ilman offload-tietoja.

### `AsyncLink` ja `OwnedBuf`

`OwnedBuf` on puskuripoolin omistuksen abstraktio: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (palauttaa `false`, jos tila ei riitä), `truncate`, `capacity` sekä valinnaiset `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` toteuttaa tämän traitin.

`AsyncLink<B: OwnedBuf>` ei sido ajonaikaista ympäristöä, ja sen palauttama future ei sisällä `Send`-rajoitusta:

- `meta`: palauttaa `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: lähettää tai vastaanottaa ja palauttaa puskurin; palauttaa `(tulos, buf)`.
- `recv_meta_from(buf)`: vastaanottaa myös `RxMeta`-metatiedot; `recv_meta_bytes` vastaanottaa tiedot suoraan `BytesMut`-puskuriin, ja tukeutumattomat taustajärjestelmät palauttavat `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: epäblokoivat nopeutetut reitit; `None` tarkoittaa `WouldBlock`-tilaa tai tuen puuttumista.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: varaavat päätä, käärivät datan paikallaan ja lähettävät valmiiksi pakatun puskurin.
