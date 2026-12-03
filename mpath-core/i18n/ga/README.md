# Comhsholáiríocht Aisghluaiseach Iolrach-Slighe

Is meaisín stáit í `MpSession` chun comhsholáiríocht aisghluaiseach iolrach-slighe gan I/O: cuireann an glaoiche na datagrams a fhaighte in éagmais le `Instant` isteach, agus tógann datagrams ar seoladh. Déantar an chliseadh lámh, spás uimhreacha neamhspleách pacán ar gach slighe, athsheoladh roghnach tras-slighe, socrú sruth agus rialú teannais uile laistigh den mheaisín stáit.

Is féidir sa seisiún céanna `Control` / `Highspeed` / `Smooth` a roghnú de réir srutha do chanál sheolta, coinníonn gach slighe dhá chanál rialaithe teannais, gasta agus réidh; is féidir slighe a chur leis, a chur as feidhme, a ghlacadh san áit chéanna agus a athnasc, chun il-chárta líonra, turaíocht agus idirghabháil garrán a chur in iúl.

Ní bhraitheann an croí ar am rith asinchrónach. Athúsáidtear cruth líne [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), athúsáidtear alogartam teannais [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), féach ar [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) agus [hio](https://atomgit.com/net3/hio) do dhriogadh asinchrónach.

## Perfortáil

${ ./bench/overview.md }

## Úsáid agus Eangáil

```rust
//! Taispeáintean dhá chomhpháirtí `MpSession` gan am rith a bhunú ar chúile ciorclach sa chuimhne, agus sonraí a mhalartú.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Tóg na datagrams ar seoladh don chuar seo, cuir le gach pacán sa chomhpháirtí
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

  // Réamhshocraíonn an t-achar seirbhíse an port áitiúil, agus cuirtear slighe an tseirbhéire leis go gníomhach ón gcliaint.
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Cliseadh lámh tras-imeartha, go dtí go nglacann an bheirt Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Oscail sruth ordaithe gasta, scríobh agus críochnaigh
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Tiomnaigh athchóipeáil sa chomhpháirtí, tóg an chodán iomlán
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

Cruthaíonn `new(role, cfg, local_port_li, now)` seisiún; fiosraíonn `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` staid an naisc.

Is ionad sonra é `on_datagram(path_id, &[u8], now)` agus `on_datagram_bytes(path_id, Bytes, now)` gan chóipeáil nialasach, ag filleadh líon na mbyte a chealaítear. Is ionad earrach é `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, nó úsáid `poll_transmit_into` de `TxSink` chun a scríobh ar an áit chéanna isteach sa phula buafón an ghlaoiche. Filleadh `next_timer(now)` an chéad am eile a theastaíonn chun tiomáint.

Eangáil srutha: cruthaíonn `open_stream(class, ordered)` sruth, scríobhann `queue_send` / `queue_send_or_return`, críochnaíonn `finish_stream` an seoladh, tógann `poll_chunk` `Chunk { stream, data, fin }`, is féidir le `set_stream_class` an chanál a athrú in áit chéanna do shruth gníomhach.

Déantar datagrams neamhaisghluaiseacha ar leibhéal seisiúin a láimhseáil ag `max_datagram_payload`, `queue_datagram` agus `poll_datagram`.

### Bainistíocht Slighe

Cuirtear slighe leis `add_path` / `add_path_with_caps` / `add_path_with_meta` agus filleadh uimhir na slighe. Roghnaíonn `add_path_with_meta` an MTU tosaigh agus an teorainn uachtair suicheála de réir clúin seolta: tosaíonn IPv4 ó 1340 byte, teorainn 1472; tosaíonn IPv6 ó 1200 byte, teorainn 1452; is féidir le gáire ollmhór framaí a shroicheadh 8972. Nuair a bhíonn `MAY_FRAGMENT` ann, caighthítear an suicheáil in aghaidh; nuair nach gceadaítear scaipeadh, cuimhníonn `on_path_emsgsize` an teorainn uachtair le RTT nialasach ansin suicheáil in aghaidh le céimeanna agus stad luath. Nuair a oibríonn pacáin bheaga go gnáthmhar ach go gcailltear pacáin mhóga go leanúnach, dearctar poll dub; laghdaítear ar 1200 ansin caithfidh 3, 8, 15, 30 soicind agus suich amach arís.

- Glacann `add_path_at` le suíomh as feidhme le nasc nua in áit chéanna, ag coinníl staid uimhreacha pacán an naisc.
- Cuirtear `retire_path` / `retire_stale_path` slighe sonraithe nó slighe gan freagra ar feadh tréimhse fada as feidhme; fiosraíonn `free_path_slot_cnt` suíomhanna atá in aiseag.
- Athnascann `rebind_path` an comhpháirtí tar éis athrú seolta; aimsíonn `find_rebind_path` slighe atá in ann a athnasc.
- Comharthaíonn `on_path_lost` go bhfuil an tslighe caillte; dúnann `drain_path` tar éh na bpacáin ar bhealach a sheoladh.
- Coinníonn `register_peer_addr` / `is_known_peer` seoltaí comhpháirtí inlógtha; láimhseálann `observed_addr` / `announce_observed_addr` seoltaí breathnaithe NAT.

### Sruthanna, Teannas agus Datagrams

Roinneann `StreamClass` `Control` (comharthaíocht agus comhadlár), `Highspeed` (bailíocht sa tulra) agus `Smooth` (cúlra agus móin mhín); ord socrú `Control > Highspeed > Smooth`, coinníonn `Smooth` teorainn íochtarach in aghaidh omlaí. Athraíonn `set_congestion_mode(mode, now)` mód `mpath-cc` ar gach slighe neamhaisghluaiseach.

Is iad `Probe`, `Active`, `Standby`, `Draining`, `Closed` staidi `PathState`; cinneann `is_live` an bhfuil an tslighe in ann sruth a iompar fós. Aithníonn `CloseReason` dúnadh gnáth, amaí, fual, earráid chomhsholáiríochta, diúltú, mí-chomhoiriúnú leabhrán agus mí-mhalartú seisiúin.

### Breathnú

Filleadh `stats()` `SessionStats`, ina gcuimsítear staid, uimhir seisiúin, líon slighe, líon slighe gníomhacha, fuinneog agus byte ar bhealach, ráta cabhrála agus ráta greamaithe, `srtt` is lú, móin chuairte is mó, ráta caillteachta is measa, líon pacáin athsheolta, buafón glacála agus cuile seolta.

Líonn `path_stat_into(&mut Vec<PathStat>)` scannán slighe ar shlí, ina gcuimsítear `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. Soláthraíonn `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` fiosracht aon cháith.

### Cruth Líne agus FEC

Soláthraíonn modúl `wire` ceann pacáin 11 byte, frámaí comhcheangalacha, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` agus `PacketKind` agus eile; is féidir sonraí a bhunú nó a sheiceáil seachas seisiún.

Soláthraíonn modúl `fec` `FecEncoder`, `FecDecoder` agus `FecParityFrame`, ag soláthar ceartú earráid chomhpháirceach seachas seisiún; rialaíonn `fec_group_len` agus `fec_parity_cnt` i `MpConfig` an cóimheas réamhshocraithe sa seisiún.

### Suimiú

| Réiteach                           | Luach réamhshocraithe | Ciall                                  |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472           | MTU tosaigh agus uachtair              |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB        | Fuinneog seisiúin                      |
| `path_max`                         | 32                    | Teorainn uachtar slighe                |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16             | Móin agus anmhrú dearbhaithe           |
| `keepalive` / `idle_timeout`       | 15 s / 60 s           | Coimhéad saolachais agus amaí suaimhne |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                 | Grúpa FEC agus líon pacáin barúla      |
| `cc`                               | Réamhshocraithe       | Suimiú rialaithe teannais slighe       |

## Sonraí Mheaitseachta Perfortáil

${ ./bench/detail.md }
