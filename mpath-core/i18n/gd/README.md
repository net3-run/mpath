# Pròtacal Ghluasad Earbsach Ioma-shlighe

'S e machairn-staid ghlusaid earbsach ioma-shlighe gun I/O a th' ann an `MpSession`: bidh an neach-gairm a' cur dàtagraman fhaighichte agus `Instant` a-steach, agus a' toirt a-mach dàtagraman ri cur a-mach. Tha gabhail-làimhe, spàs neo-eisimeileach àireamh-pacaid air gach slighe, ath-chur roghnach eadar-slige, sgèileadh sruth is smachd-choingeachaidh air fad air an dèanamh taobh a-staigh na machairn-staid.

Faodaidh an aon sheisean conalan cur a-mhais a thaghadh a rèir sruth: `Control` / `Highspeed` / `Smooth`. Tha gach slighe a' cumail dà chonal smachd-choingeachaidh, àirde is cothromach. Faodar slighean a bhrosnachadh, a cheannach, a ghabhail gu àite is a cheangal a-ris, airson ioma-chàraid-lìn, siubhal is sùbhadh foillt.

Cha bhith an cridhe a' gabhail ris an t-suidheachaidh asionach. Tha fòrmat-wair a' cleachdadh a-rithist [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), tha algorithm-choingeachaidh a' cleachdadh a-rithist [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), thoir sùil air dràibhear asionach [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) is [hio](https://atomgit.com/net3/hio).

## Coileanaidh

${ ./bench/overview.md }

## Cleachdadh is Eadar-aghaidh

```rust
//! Taisbeanadh a' stèidheachadh dà chom-pàirtiche `MpSession` gun uidheam-druidhteach air cuairt-lùibhe cuimhne, agus dàta a choimheadh.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Thoir a-mach dàtagraman air a bhith a' feitheinn a' chuibhle seo, gach pacaid ris an eile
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

  // Biodh an seirbheis a' cur port-ionadail aghaidh; cuiridh an neach-cleachdaidh slighe an t-seirbheis a-ris gu gnìomhach
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Gabhail-làimhe air adhart is air ais, gus an tèid an dà chom-pàirtiche a-steach gu Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Fosgail sruth ìomhaichte àirde; sgrìobh is deartaich
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Dràibh an eile a dhèanamh ath-chur; thoir a-mach bloca slàn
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

`new(role, cfg, local_port_li, now)` a' cruthachadh seisean; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` a' sgrùdadh staid a' cheangail.

Is e `on_datagram(path_id, &[u8], now)` is `on_datagram_bytes(path_id, Bytes, now)` gun chothromachadh a' dol a-steach do dhàta; is e an àireamh bhiotean air an cleachdadh an toradh. Is e `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` a' dol a-mach do dhàta, no `poll_transmit_into` le `TxSink` a sgrìobhadh gu tur sa bhall-coibhneas aig an neach-gairm. Thairg `next_timer(now)` an ath àm far a bheil feum air dràibheadh.

Eadar-aghaidh sruth: `open_stream(class, ordered)` a' cruthachadh sruth, `queue_send` / `queue_send_or_return` a' sgrìobhadh, `finish_stream` a' deartachadh cur a-mach, `poll_chunk` a' toirt a-mach `Chunk { stream, data, fin }`, `set_stream_class` a' comarrachadh conal air sruth gnìomhach gu àite.

Tha dàtagraman earbsach aig ìre a' chinn air an cur a-steach le `max_datagram_payload`, `queue_datagram` is `poll_datagram`.

### Riaghladh Slighean

Bidh `add_path` / `add_path_with_caps` / `add_path_with_meta` slighean a bhrosnachadh is àireamh slighe a' toirt a-mach. `add_path_with_meta` a' taghadh MTU toiseach is àrd-ìre sgrùdaidh a rèir teaghlaich seòlaidh: bho 1340 bhiotag air IPv4, àrd-ìre 1472; bho 1200 bhiotag air IPv6, àrd-ìre 1452; faodaidh iomradh jumbo a ruigh 8972. Nuair a tha `MAY_FRAGMENT` ann, leumaidh e sgrùdadh sa mheadhnaidh; nuair nach eil sgaradh ri fhaighinn, bidh `on_path_emsgsize` a' cur an àrd-ìre sìos le ùine RTT neoni, an uair sin a' sgrùdadh suas le ceum-àite is ceum-urramh. Ma tha pacaid bheag ceart ach pacaid mòr a' call gu cunbhalach, mìnich sgàin, tuit gu 1200 an uair sin a' cur air ais le maill 3, 8, 15, 30 diogan.

- `add_path_at` a' gabhail slòca ceannach gu àite le slighe ùr, a' cumail staid àireamh-pacaid na slighe.
- `retire_path` / `retire_stale_path` a' ceannach slighe sònraichte no slighe gun fhreagairt fad-ùine; `free_path_slot_cnt` a' sgrùdadh slòcanan air an cur a-mach.
- `rebind_path` a' ceangal a-ris an eile às deidh atharrachadh seòlaidh; `find_rebind_path` a' lorg slighean air an ceangal a-ris.
- `on_path_lost` a' comarrachadh sgaradh slighe; `drain_path` a' dùnadh às deidh pacaidan siubhailte a chur far.
- `register_peer_addr` / `is_known_peer` a' cumail seòlaidhean com-pàirtiche a ghabhas gabhail; `observed_addr` / `announce_observed_addr` a' dèiligeadh ri seòlaidhean NAT a choinnichear ris.

### Sruth, Coingeachadh is Dàtagraman

`StreamClass` a' roinn `Control` (comharrachadh is cataloig), `Highspeed` (bratach ro-innse) is `Smooth` (cùl-ionadail is ìomhaighean); òrdugh sgèileaidh `Control > Highspeed > Smooth`, `Smooth` a' cumail ìre as ìsle an aghaidh falamhaidh. `set_congestion_mode(mode, now)` a' tionndadh modh `mpath-cc` air gach slighe gun earbsachd.

`PathState` a' gabhail `Probe`, `Active`, `Standby`, `Draining`, `Closed`; bidh `is_live` a' dearbhadh a bheil slighe fhathast comasach air trafag a chumail. Tha `CloseReason` a' sgaradh dùnadh àbhaisteach, ùine, fallaidh, mearachd-pròtacail, dhiùbhraigh, mì-mheasgachadh tasgaidh is mì-choileachadh seisean.

### Sgrùdadh

`stats()` a' toirt a-mach `SessionStats`, a' gabhail staid, àireamh seisein, àireamh slighean, slighean gnìomhach, uinneagan is biotagan siubhailte, ìre thar-gabhail is ìre-pacing, `srtt` as lugha, dàimh-cùige as motha, ìre call as miosa, àireamh pacaidan ath-chur, buffer-gabhail is còta cur a-mach.

`path_stat_into(&mut Vec<PathStat>)` a' lìonadh snapshot gach slighe; raointean a' gabhail `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. Tha `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` a' toirt sgrùdadh aon-araon.

### Fòrmat-wair is FEC

Tha modhul `wire` a' toirt a-mach ceann-phacaid 11 bhiotag, framaichean comharrachail, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` is `PacketKind`; ghabhar leothan a chur suas no a sgrùdadh gun sheisean.

Tha modhul `fec` a' toirt a-mach `FecEncoder`, `FecDecoder` is `FecParityFrame`, a' toirt ceartachadh mearachd ro-raonach fo ghrupan a-muigh an seisein; tha `fec_group_len` is `fec_parity_cnt` ann an `MpConfig` a' smachd na reulachd àbhaisteach san t-seisean.

### Suimeadh

| Raon                               | Luach àbhaisteach | Ciall                                     |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472       | MTU toiseach is àrd-ìre                   |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB    | Uinneag an t-seisein                      |
| `path_max`                         | 32                | Àrd-ìre slighean                          |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16         | Dìolachadh is seachdain aonaichte         |
| `keepalive` / `idle_timeout`       | 15 s / 60 s       | Coimeas beòth is ùine fàgaidh             |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0             | Sgaradh FEC is àireamh pacaidan dearbhadh |
| `cc`                               | Àbhaisteach       | Suimeadh smachd-choingeachaidh slighe     |

## Mion-sgrùdadh Coileanaidh

${ ./bench/detail.md }
