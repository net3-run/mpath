# Multvoja Fidebla Transporta Protokolo

`MpSession` estas sen-I/O multvoja fidebla transporta stato-maŝino: la vokanto enmetas la ricevitajn datagramojn kaj `Instant`, kaj elprenas sendendajn datagramojn. Interŝako, sendependa sekvenca numerospaco por ĉiu vojo, intervoja selekta resendado, flu-ordigado kaj kongestokontrolo – ĉio okazas ene de la stato-maŝino.

La sama sesio povas laŭ fluo elekti sendokanalon `Control` / `Highspeed` / `Smooth`; ĉiu vojo tenas du kongestokontrolajn kanalojn – rapidan kaj glatan. Vojojn eblas aldoni, retiri, surloke preni kaj re-ali, por pluraj retokartoj, vagado kaj difekto-ŝalto.

La kerno ne dependas de asinkrona runmedio. La linia formato reuzas [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), la kongesta algoritmo reuzas [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asinkrona gvidado vidas [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) kaj [hio](https://atomgit.com/net3/hio).

## Presto

${ ./bench/overview.md }

## Uzo kaj Interfaco

```rust
//! Montras du sen-runmedion `MpSession` finojn establitajn sur memora buklejo, kaj interŝanĝas datumojn.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Prenas ĉi-rondajn sendendajn datagramojn, pakon post pako donante al la kontraŭfina paro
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

  // La servilo antaŭmetas lokean porton; la kliento aktive aldonas la servilan vojon
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Aŭde-sende interŝakojn, ĝis ambaŭ eniras en Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Malfermas rapidan ordatan fluon, skribas kaj finas
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Gvidas la kontraŭan rekonstruon, prenas la plenan fragmenton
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

`new(role, cfg, local_port_li, now)` kreas sesion; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` enketas konektan staton.

Datumejo estas `on_datagram(path_id, &[u8], now)` kaj sen-kopia `on_datagram_bytes(path_id, Bytes, now)`; la reveno estas la konsumataj bajtoj. Datumero estas `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, aŭ per `TxSink`-a `poll_transmit_into` por skribi surloke en la vokantan bufron. `next_timer(now)` revenas la sekvantan gvidendan momenton.

Flu-interfaco: `open_stream(class, ordered)` kreas fluon, `queue_send` / `queue_send_or_return` skribas, `finish_stream` finas sendadon, `poll_chunk` prenas `Chunk { stream, data, fin }`, `set_stream_class` povas surloke ŝanĝi la kanalon de aktiva fluo.

Sesi-nivela nefidebla datagramoj estas traktataj per `max_datagram_payload`, `queue_datagram` kaj `poll_datagram`.

### Voja Administrado

`add_path` / `add_path_with_caps` / `add_path_with_meta` aldonas vojon kaj revenas vojnomboron. `add_path_with_meta` laŭ adresfamilio elektas unuan MTU-n kaj esplorlimon: IPv4 komencas je 1340 bajtoj, limo 1472; IPv6 komencas je 1200 bajtoj, limo 1452; grandkadro-peto iras ĝis 8972. Kun `MAY_FRAGMENT` oni saltas supran esploron; kiam fragmentado ne estas subtenata, `on_path_emsgsize` nul-RTT-restringas la supran limon, tiam laŭ loka tereno kaj frua-cesanta paŝo supren eksploratas. Kiam malgrandaj pakoĵoj normaj sed grandaj pakoĵoj konstante perdatas, oni konstatas nigran truon, malkorbas al 1200 kaj re-esploratas per 3, 8, 15, 30 sekundoj de retiriĝa paŝo.

- `add_path_at` per nova ligo surloke prenas retrititan ŝluĝon, konservante la linian pako-numeran staton.
- `retire_path` / `retire_stale_path` retiru indikatan aŭ longtempe senrespondecan vojon; `free_path_slot_cnt` enketas rekupereblajn ŝluĝojn.
- `rebind_path` re-alias la kontraŭfinon post adresŝanĝo; `find_rebind_path` serĉas re-alieblajn vojojn.
- `on_path_lost` markas vojan perdon; `drain_path` fermas post malplenaĝo de envojaj pakoĵoj.
- `register_peer_addr` / `is_known_peer` tenas akcepteblajn kontraŭfinajn adresojn; `observed_addr` / `announce_observed_addr` traktas NAT-observitajn adresojn.

### Fluoj, Kongesto kaj Datagramoj

`StreamClass` dividas en `Control` (signalado kaj katalogo), `Highspeed` (antaŭscena maso) kaj `Smooth` (fona kaj malalta latenteco); la ordiga ordo estas `Control > Highspeed > Smooth`, `Smooth` konservas kontraŭ-ĉasiglimon. `set_congestion_mode(mode, now)` ŝanĝas `mpath-cc`-reĥimon por ĉiuj nefideblaj vojoj.

`PathState` estas `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` decidas ĉu ankoraŭ kapabla porti trafikon. `CloseReason` distingas normalan fermadon, tempestriko, okupateco, protokola eraro, rifuzo, versio-malcoinkordo kaj sesio-malcoinkordo.

### Observado

`stats()` revenas `SessionStats`, enhavante staton, sesionomboron, vojnomboron, aktivajn vojnomboron, fenestron kaj envojaĉajn bajtojn, liveradrapidon kaj gvid-rapidecon, minimuman `srtt`, maksimuman vicig-varton, plej-malbonan pako-perdon, resenditajn pakoĵojn, ricevbujron kaj sendovicon.

`path_stat_into(&mut Vec<PathStat>)` plenigas vojn postojn, kampoj enhavas `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ofertas unukampajn enketojn.

### Linia Formato kaj FEC

La `wire` modulo eksportas 11-bajan pakkapulinon, kombeneblajn kadrojn, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` kaj `PacketKind`-tipojn; eblas konstrui aŭ kontroli pakoĵojn ekster la sesio.

La `fec` modulo eksportas `FecEncoder`, `FecDecoder` kaj `FecParityFrame`, ofertante grupan antaŭan erarkorektadon ekster la sesio; `MpConfig`-a `fec_group_len` kaj `fec_parity_cnt` kontrolas la defaŭtan proporcion ene de la sesio.

### Agordo

| Kampo                              | Defaŭta valoro | Signifiko                               |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Komenco kaj limo de MTU                 |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Sesia fenestro                          |
| `path_max`                         | 32             | Voja limo                               |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Retardata kaj reduktita-amplekso rekono |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Viviga kaj senaktiva tempo              |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC grupoj kaj kontrolaj pakoĵoj        |
| `cc`                               | Defaŭta        | Voja kongestokontrola agordo            |

## Detaloj de Presta Testado

${ ./bench/detail.md }
