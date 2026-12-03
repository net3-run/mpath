# Monireitin luotettava siirtovaltuusprotokolla

`MpSession` on I/O-vapaa monireitin luotettavan siirtovaltuuden tilakone: kutsuja syöttää saadut datagrammit ja `Instant`-hetket sisään ja ottaa lähetettävät datagrammit irti. Kättely, reittiin liittyvät itsenäiset paketinumeroväli, reitit välillä tapahtuva selektiivinen uudelleenlähettäminen, virtauksen ajoitus ja tukosvalvonta hoituvat kokonaan tilakoneessa.

Samassa istunnossa voi virtauksen mukaan valita `Control` / `Highspeed` / `Smooth` -lähetyskanavan; jokainen reitti ylläpitää nopeaa ja tasaista tukosvalvontakanavia. Reittejä voidaan lisätä, siirtää pois käytöstä, ottaa haltuun paikan päällä ja uudelleen sitoa, mikä palvelee useaa verkkokorttia, vaeltelua ja virhevaihtoa.

Ydin ei riipu asynkronisesta ajonaikaympäristöstä. Kaapelimuoto hyödyntää [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), tukosvalvontalgoritmit hyödyntävät [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asynkroniset ohjaimet löytyvät [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ja [hio](https://atomgit.com/net3/hio).

## Suorituskyky

${ ./bench/overview.md }

## Käyttö ja rajapinta

```rust
//! Esimerkki kahden ajonaikavapaan `MpSession`-kumppanin luomisesta muistissa olevassa loopback-jonossa ja datan vaihtamisesta.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Hae tämän kierroksen lähetettävät datagrammit ja siirrä ne paketti paketilta kumppanille
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // Palvelin asettaa paikallisen portin ennakkoon, asiakas lisää palvelimen reitin aktiivisesti
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Kättely menojonossa ja paluussa, kunnes molemmat ovat Aktiivisessa tilassa
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Avaa nopea järjestetty virtaus, kirjoita ja lopeta
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Ohjaa kumppanin uudelleenkokoonpanoa ja hae täydellinen lohko
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` luo istunnon; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps` ja `peer_mtu` palauttavat yhteyden tilatiedot.

Data-syöttö on `on_datagram(path_id, &[u8], now)` ja nollakopioinen `on_datagram_bytes(path_id, Bytes, now)`, paluuarvo on kulutettujen tavujen määrä. Data-ulostulo on `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, tai käytä `TxSink`:n `poll_transmit_into`-menetelmää kirjoittaakseen paikan päällä kutsujan välimuistipooliin. `next_timer(now)` palauttaa seuraavan ohjauksen vaativan hetken.

Virtausrajapinta: `open_stream(class, ordered)` luo virtauksen, `queue_send` / `queue_send_or_return` kirjoittaa, `finish_stream` lopettaa lähetyksen, `poll_chunk` hakee `Chunk { stream, data, fin }`, ja `set_stream_class` voi vaihtaa aktiivisen virtauksen kanavan paikan päällä.

Istuntotason epäluotettavat datagrammit käsitellään `max_datagram_payload`:n, `queue_datagram`:n ja `poll_datagram`:n avulla.

### Reittien hallinta

`add_path` / `add_path_with_caps` / `add_path_with_meta` lisää reitin ja palauttaa reittitunnisteen. `add_path_with_meta` valitsee alku-MTU:n ja tutkimuksen ylärajan osoitteisperheen mukaan: IPv4 alkaa 1340 tavusta, yläraja 1472; IPv6 alkaa 1200 tavusta, yläraja 1452; jättipaketin ohjeistus voi nousta 8972:een. `MAY_FRAGMENT`-lipun ollessa käytössä yläsuunnan tutkimus ohitetaan; jos epäjakoista siirtoa tuetaan, `on_path_emsgsize` kapeutuu nolla RTT:llä ylärajaa, jonka jälkeen tutkitaan ylöspäin tasolan ja ennakkopysäytyksen askelkoon mukaan. Pienet paketit toimivat normaalisti mutta suuret paketit katoavat perättäin, jolloin määritys on musta aukko; palautumisen jälkeen 1200-tavuun tutkimus tehdään uudelleen 3, 8, 15 ja 30 sekunnin palautusviiveillä.

- `add_path_at` ottaa uuden yhdistyksen haltuun poistettua slot-ta paikan päällä, säilyttäen linjan paketinumero-tilan.
- `retire_path` / `retire_stale_path` siirtää määrätyn tai pitkään vastaamattoman reitin pois käytöstä; `free_path_slot_cnt` kysyy palautettavia slot-teja.
- `rebind_path` sitoo kumppanin uudelleen osoitteen muuttuessa; `find_rebind_path` löytää uudelleen sitomiset reitit.
- `on_path_lost` merkitsee reitin menetykseksi; `drain_path` sulkee reitin, kun matkassa olevat paketit on tyhjennetty.
- `register_peer_addr` / `is_known_peer` ylläpitää hyväksyttäviä kumppaniosoitteita; `observed_addr` / `announce_observed_addr` käsittelee NAT-havainnositteet.

### Virtaukset, tukosvalvonta ja datagrammit

`StreamClass` jakautuu `Control` (viestintä ja hakemistot), `Highspeed` (etualan massalähetys) ja `Smooth` (taustalähetys ja matala viive) -luokkiin; ajoituksen järjestys on `Control > Highspeed > Smooth`, ja `Smooth` säilyttää nälkää ehkäisevän alarajan. `set_congestion_mode(mode, now)` vaihtaa `mpath-cc`-tilan kaikille epäluotettaville reiteille.

`PathState` on `Probe`, `Active`, `Standby`, `Draining` tai `Closed`; `is_live` toteaa, voi reitti yhä kantaa liikennettä. `CloseReason` erottaa normaalista sulkemisesta, aikakatkaisusta, varattuneesta tilasta, protokolavirheestä, hylkäyksestä, versioerosta ja istuntoerosta.

### Seuranta

`stats()` palauttaa `SessionStats`:n, joka sisältää tilan, istuntotunnisteen, reittimäärän, aktiivisten reittien määrän, ikkunan ja matkassa olevat tavut, toimitusnopeuden ja tempotusnopeuden, pienimmän `srtt`:n, enimmäisvilkun viiveen, pahimman pakkokadon, uudelleenlähetettyjen pakettien lukumäärän, vastaanottovälimuistin ja lähetysjonon.

`path_stat_into(&mut Vec<PathStat>)` täyttää reittikohtaiset hetkennäköt; kentät sisältävät `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte` ja `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered` ja `path_rx_byte` palauttavat yksittäisiä arvoja.

### Kaapelimuoto ja FEC

`wire`-moduuli vie 11 tavun paketin otsikon, yhdistettävät puit, `AckFrame` / `SackRange`-, `Hello` / `HelloAck`-, `CloseReason`- ja `PacketKind`-tyypit; paketteja voidaan rakentaa tai tarkastella istuntoa ilman.

`fec`-moduuli vie `FecEncoder`:in, `FecDecoder`:in ja `FecParityFrame`:n, tarjoamalla lohkotetun etukäteen virhekorjauksen istunnon ulkopuolella; `MpConfig`:n `fec_group_len` ja `fec_parity_cnt` ohjaavat istunnon sisäisiä oletussuhdelukuja.

### Asetukset

| Kenttä                             | Oletusarvo     | Merkitys                                     |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Alkuperäinen ja yläraja-MTU                  |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Istunnon ikkuna                              |
| `path_max`                         | 32             | Reittien yläraja                             |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Vastauksen viive ja harvennetut kuittaukset  |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Elävyydenvarmistus ja tyhjyyden aikakatkaisu |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC-lohkot ja pariteettipakettien määrä      |
| `cc`                               | oletus         | Reittien tukosvalvontaa koskevat asetukset   |

## Suorituskykyarvioinnin yksityiskohdat

${ ./bench/detail.md }
