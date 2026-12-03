# Bide anitzeko garraio-protokolo fidagarria

`MpSession` I/Orik gabeko bide anitzeko garraio fidagarrirako egoera-makina da: deitzaileak jasotako datagramak eta `Instant` sartzen ditu, eta bidaltzeko dauden datagramak ateratzen ditu. Esku-emaitea, bide bakoitzeko pakete-zenbakien espazio independentea, bideen arteko birtransmisio selektiboa, korronteen antolaketa eta kongestio-kontrola egoera-makinaren barruan egiten dira.

Sesio berean, korronte bakoitzeko `Control` / `Highspeed` / `Smooth` bidalketa-kanalak aukera daitezke, eta bide bakoitzak abiadura handiko eta leuneko bi kongestio-kontrol kanal mantentzen ditu; bideak gehitu, erretiratu, tokian bertan hartu eta berriz lotu daitezke, sare-txartel anitzetarako, ibiltaritzarako eta hutsegite-aldaketarako.

Muina ez dago exekuzio asinkronikoko ingurunearen menpe. Hariko formatuak [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) berrerabiltzen du, kongestio-algoritmoek [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) berrerabiltzen dute, eta gidari asinkronikoetarako ikus [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) eta [hio](https://atomgit.com/net3/hio).

## Errendimendua

${ ./bench/overview.md }

## Erabilera eta interfazeak

```rust
//! Memoriako loopback-ilara batean exekuzio-ingurunerik gabeko bi `MpSession` parekide ezartzen eta datuak trukatzen erakusten du.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Atera txanda honetan bidaltzeko dauden datagramak, eta eman pakete-pakete parekideari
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

  // Zerbitzariak aldez aurretik ezartzen du tokiko ataka, eta bezeroak bere ekimenez gehitzen du zerbitzariaren bidea
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Egin esku-emaitea aurrera eta atzera, bi aldeak Active egoeran sartu arte
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Ireki abiadura handiko korronte ordenatua, idatzi eta amaitu
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Bultzatu parekidearen berrantolaketa, eta atera zati osoa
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

`new(role, cfg, local_port_li, now)`-k sesioa sortzen du; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps` eta `peer_mtu` erabiliz konexioaren egoera kontsulta daiteke.

Datu-sarrerak `on_datagram(path_id, &[u8], now)` eta kopia zero duen `on_datagram_bytes(path_id, Bytes, now)` dira, eta itzulitako balioa kontsumitutako byte kopurua da. Datu-irteera `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` da, edo `TxSink`-en `poll_transmit_into` erabil daiteke deitzailearen buffer-biltegian bertan idazteko. `next_timer(now)`-k bultzatu behar den hurrengo unea itzultzen du.

Korronte-interfazea: `open_stream(class, ordered)`-k korrontea sortzen du, `queue_send` / `queue_send_or_return`-ek idazten dute, `finish_stream`-ek bidalketa amaitzen du, `poll_chunk`-ek `Chunk { stream, data, fin }` ateratzen du, eta `set_stream_class`-ek korronte aktibo baten kanala bertan alda dezake.

Sesio-mailako datagrama ez-fidagarriak `max_datagram_payload`, `queue_datagram` eta `poll_datagram` bidez kudeatzen dira.

### Bideen kudeaketa

`add_path` / `add_path_with_caps` / `add_path_with_meta`-ek bidea gehitzen dute eta bide-zenbakia itzultzen dute. `add_path_with_meta`-k hasierako MTUa eta sondatzearen goi-muga aukeratzen ditu helbide-familiaren arabera: IPv4-n 1340 bytetik abiatuta eta 1472ko muga, IPv6-n 1200 bytetik abiatuta eta 1452ko muga, eta marko erraldoien iradokizuna 8972ra iritsi daiteke. `MAY_FRAGMENT` dagoenean, goranzko sondatzea saltatzen da; zatiketarik ez dagoenean, `on_path_emsgsize` bidez RTT zeroan goiko muga estutzen da, eta gero lautaden eta goiz gelditzeko urratsen arabera gora sondatzen da. Pakete txikiak ondo dabiltza eta handiak etengabe galtzen direnean, zulo beltza dela jotzen da; 1200ra itzuli ondoren, 3, 8, 15 eta 30 segundoko atzerapenekin berriro sondatzen da.

- `add_path_at`-k esteka berri batekin erretiratutako zirimola tokian bertan hartzen du, eta lerroaren pakete-zenbakien egoera mantentzen du.
- `retire_path` / `retire_stale_path`-ek zehaztutako bidea edo denbora luzez erantzunik ez duen bidea erretiratzen dute, eta `free_path_slot_cnt`-k berreskura daitezkeen zirimolak kontsultatzen ditu.
- `rebind_path`-k helbidea aldatu ondoren parekidea berriz lotzen du, eta `find_rebind_path`-k berriz lotu daitekeen bidea bilatzen du.
- `on_path_lost`-k bidea galdu gisa markatzen du, eta `drain_path`-ek bidean dauden paketeak hustu ondoren ixten du.
- `register_peer_addr` / `is_known_peer`-ek onar daitezkeen parekide-helbideak mantentzen dituzte, eta `observed_addr` / `announce_observed_addr`-ek NAT bidez behatutako helbideak kudeatzen dituzte.

### Korronteak, kongestioa eta datagramak

`StreamClass`-ek `Control` (seinalizazioa eta direktorioak), `Highspeed` (lehen planoko bidalketa masiboak) eta `Smooth` (atzeko planoa eta latenzia baxua) ditu; antolaketa-ordena `Control > Highspeed > Smooth` da, eta `Smooth`-ek gosez hiltzea ekiditeko gutxieneko muga mantentzen du. `set_congestion_mode(mode, now)`-k bide ez-fidagarri guztietan `mpath-cc` modua aldatzen du.

`PathState`-k `Probe`, `Active`, `Standby`, `Draining` eta `Closed` balioak ditu, eta `is_live`-k oraindik trafikoa eraman dezakeen zehazten du. `CloseReason`-ek itxiera normala, denbora-agortzea, lanpetzea, protokolo-errorea, ukatzea, bertsio-desberdintasuna eta sesio-desberdintasuna, besteak beste, bereizten ditu.

### Behaketa

`stats()`-ek `SessionStats` itzultzen du, eta egoera, sesio-zenbakia, bide-kopurua, bide aktiboen kopurua, leihoak eta bidean dauden byteak, entregatze-abiadura eta pacing-abiadura, gutxieneko `srtt`, gehienezko ilaratze-atzerapena, pakete-galera tasik okerrena, birtransmititutako pakete-kopurua, jasotze-buffera eta bidalketa-ilara biltzen ditu.

`path_stat_into(&mut Vec<PathStat>)`-k bide bakoitzaren istantanekoa betetzen du, eta eremuetan `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte` eta `mtu` daude. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered` eta `path_rx_byte`-k banakako kontsultak eskaintzen dituzte.

### Hariko formatua eta FEC

`wire` moduluak 11 bytetako pakete-burukoa, marko konbinagarriak eta `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` eta `PacketKind` bezalako motak esportatzen ditu, eta sesiotik kanpo paketeak eraiki edo aztertu daitezke.

`fec` moduluak `FecEncoder`, `FecDecoder` eta `FecParityFrame` esportatzen ditu, eta sesiotik kanpo taldekako aurrerako errore-zuzenketa eskaintzen du; `MpConfig`-eko `fec_group_len` eta `fec_parity_cnt`-ek sesio barruko lehenetsitako proportzioa kontrolatzen dute.

### Konfigurazioa

| Eremua                             | Lehenetsitako balioa | Esanahia                                                   |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472          | Hasierako eta goi-mugako MTUa                              |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB       | Sesioaren leihoa                                           |
| `path_max`                         | 32                   | Bideen goi-muga                                            |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16            | Atzerapena eta maiztasun murriztuko berrespenak            |
| `keepalive` / `idle_timeout`       | 15 s / 60 s          | Bizirik mantentzea eta jarduerarik gabeko denbora-agortzea |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                | FEC taldekatzea eta paritate-pakete kopurua                |
| `cc`                               | Lehenetsia           | Bidearen kongestio-kontrolaren konfigurazioa               |

## Errendimendu-ebaluazioaren xehetasunak

${ ./bench/detail.md }
