# Többútvonalas megbízható adatküldési protokoll

Az `MpSession` I/O-mentes többútvonalas megbízható adatküldési állapotelv: a hívó a kapott datagramokat és az `Instant` időbélyegeket adja át, és a küldésre váró datagramokat vonja le. A kézfogás, az útvonalankénti független csomagszámterület, az útvonalak közötti szelektív újraküldés, az áram-ütemezés és a zsúfoltságszabályozás az állapotelvben történik.

Ugyanabban a session-ben áramonként választható a `Control` / `Highspeed` / `Smooth` küldőcsatorna; minden útvonal fenntart egy nagysebességű és egy sima zsúfoltságszabályozó csatornát. Az útvonalak bővíthetők, nyugdíjazhatók, helyben átvehetők és újrakötve tarthatók, több hálózati kártya, vándorlás és hibaelhárítás esetén.

A mag nem függ aszinkron futtatókeretről. A vezérszintű formátumot az [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), a zsúfoltságszabályozási algoritmust az [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) biztosítja; az aszinkron meghajtásért lásd: [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) és [hio](https://atomgit.com/net3/hio).

## Teljesítmény

${ ./bench/overview.md }

## Használat és interfész

```rust
//! Demó: két futtatókeret nélküli `MpSession` végpont létrehozása memóriában futó hurokoló soron, adatcsere közöttük.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // A jelenlegi körre szánt küldendő datagramok kivezétele, csomagonkénti átszolgáltatás a másik végponthoz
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

  // A szerver előre beállítja a helyi portot, a kliens aktívan hozzáadja a szerver útvonalát
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Vonalas kézfogás, mindkét fél Active állapotba kerüléséig
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Nagysebességű rendezett áram megnyitása, írás és lezárás
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // A másik végpont újrakomponálásának meghajtása, a teljes darabok kivezétele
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

A `new(role, cfg, local_port_li, now)` session-t hoz létre; a `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` a kapcsolat állapotát adja vissza.

A bemeneti adatkapuzat az `on_datagram(path_id, &[u8], now)` és a nullamásolásos `on_datagram_bytes(path_id, Bytes, now)`, a visszatérési érték a felhasznált bájtok száma. A kimeneti adatkapuzat a `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, vagy a `TxSink` `poll_transmit_into` metódusával helyben írhatók a hívó puffereplébe. A `next_timer(now)` a következő meghajtást igényló időpillanatot adja vissza.

Áram-interfész: az `open_stream(class, ordered)` áramot hoz létre, a `queue_send` / `queue_send_or_return` ír, a `finish_stream` lezárja a küldést, a `poll_chunk` `Chunk { stream, data, fin }` darabot ad vissza, a `set_stream_class` a futó áram csatornáját helyben kapcsolja.

A session-szintű nem megbízható datagramokat a `max_datagram_payload`, a `queue_datagram` és a `poll_datagram` kezeli.

### Útvonal-kezelés

Az `add_path` / `add_path_with_caps` / `add_path_with_meta` új útvonalat ad hozzá és útvonalazonositót ad vissza. Az `add_path_with_meta` címcsaládonként választ kezdeti MTU-t és feltárókorlátot: IPv4 esetén 1340 bájttól indul, 1472-ig; IPv6 esetén 1200 bájttól indul, 1452-ig; óriáscsomag-hintával 8972-ig terjed. A `MAY_FRAGMENT` esetén a felfelé irányú feltárás kihagyva van; ha a tördelést nem támogatja, az `on_path_emsgsize` nulla RTT-el szűkíti a felső határt, majd távolság- és korai leállás-lépéskorrekcióval felfelé tárja. Amikor a kis csomagok normálisan érkeznek, de a nagyok sorban elvesznek, feketelyukot diagnosztizál: 1200-ra mérsékli, majd 3, 8, 15, 30 másodperces exponenciális visszalépéssel újra próbálja.

- Az `add_path_at` új összeköttetéssel helyben átveszi a nyugdíjazott csapóhelyet, megőrizve az útvonal csomagszám-állapotát.
- A `retire_path` / `retire_stale_path` egy meghatározott vagy hosszabban válaszszorgatlan útvonalat nyugdíjaz, a `free_path_slot_cnt` a visszanyerhető csapóhelyek számát adja vissza.
- A `rebind_path` cím-módosítás után újraköti a távoli végpontot, a `find_rebind_path` az újraköthető útvonalakat keresi.
- Az `on_path_lost` elveszett útvonalat jelöl, a `drain_path` a folyamatban lévő csomagok kiürítése után lezárja.
- A `register_peer_addr` / `is_known_peer` a fogadható távoli végcímeket karbantartja, az `observed_addr` / `announce_observed_addr` a NAT-figyelt címeket kezeli.

### Áramok, zsúfoltság és datagramok

A `StreamClass` három kategóriát különböztet meg: `Control` (jelzés és katalógus), `Highspeed` (előtérbeli tömegfolyam) és `Smooth` (háttér és alacsony késleltetés); az ütemezési sorrend: `Control > Highspeed > Smooth`, a `Smooth` éhség elleni alsó határt fenntart. A `set_congestion_mode(mode, now)` minden nem megbízható útvonal `mpath-cc` módját kapcsolja.

A `PathState` értékei: `Probe`, `Active`, `Standby`, `Draining`, `Closed`; az `is_live` azt mutatja, hogy az útvonal továbbra is forgalmat tud-e szolgálni. A `CloseReason` a normális lezárást, időtúllépést, elfoglaltságot, protokollhibát, elutasítást, verzió- és session-nem-egyezést különbözteti meg.

### Megfigyelés

A `stats()` `SessionStats`-t ad vissza, amely tartalmazza az állapotot, a session-azonosítót, az útvonalak számát, az aktív útvonalak számát, az ablak és a folyamatban lévő bájtokat, a szállítási és pacing sebességet, a minimális `srtt`-t, a maximális sorozási késleltetést, a legrosszabb csomagyűrészi arányt, az újraküldött csomagok számát, a fogadói puffer és a küldői sor állását.

A `path_stat_into(&mut Vec<PathStat>)` útvonalankénti pillanatképeket tölt ki, mezői: `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. A `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` egyes mezőkre nyújt lekérdesket.

### Vezérszintű formátum és FEC

A `wire` modul 11 bájtos fejléceket, összetevhető kereteket, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` és `PacketKind` típusokat exportál, amelyek session nélküli csomagkonstrukcióra és -ellenőrzésre is alkalmasak.

A `fec` modul `FecEncoder`, `FecDecoder` és `FecParityFrame` típusokat exportál, session- kívül csoporthoz kapcsolódó előre javító kódolást biztosít; az `MpConfig` `fec_group_len` és `fec_parity_cnt` mezői szabályozzák a session-en belüli alapértelmezett arányokat.

### Konfiguráció

| Mező                               | Alapérték      | Jelentés                                           |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Kezdeti és felső MTU                               |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Session-ablak                                      |
| `path_max`                         | 32             | Útvonalak felső korlátja                           |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Megerősítés késleltetése és frekvenciaszáma        |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Élve tartás és tehetetlenségi határidő             |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC csoportméret és ellenőrzőcsomagok száma        |
| `cc`                               | Alapérték      | Útvonalankénti zsúfoltságszabályozási konfiguráció |

## Teljesítménymérés részletei

${ ./bench/detail.md }
