# Protokola Veguhestina Bawer a Çend Rê

`MpSession` meşîneka rewşê ya veguhestina bawer a çend rê ye, bê I/O: aliyê bixweber datagramên wergirtî û `Instant` dide nav, û datagramên ji bo şandinê derdixe. Destpakirin, cihên hejmarê yeksan ji bo her rêyî, nûvekirina hilbijartinê di navbera rêyan de, rêkûpêka herêşan û kontrola tijîbûnê hemû di nav meşînerê rewşê de temam dibin.

Li heman seansê, ji bo her rêşekî kanala şandinê ya `Control` / `Highspeed` / `Smooth` tê hilbijartin; her rê du kanalan kontrola tijîbûnê diparêze: zû-lez û aram. Rêyan dikare zêde bibin, bêfaal bibin, li cih werin girtin û nû werin girêdan, ji bo çend kartên torê, veşartin û veguhastina faal.

Bingeh li ser meşînera asînkron car nake. Şêweya xetê ji [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ve dubare ye, algorîtmaya tijîbûnê ji [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) ve dubare ye; ji bo meşandina asînkron [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) û [hio](https://atomgit.com/net3/hio) binêre.

## Lezn

${ ./bench/overview.md }

## Bikaranîn û Rûber

```rust
//! Nîşan dide ku li ser rêzika loopback a bîranînê du aliyan `MpSession` bê meşîner saze dike û danûstûna datayê pêk tîne.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Datagramên vî dor ji bo şandinê derdixe û pakêtek pakêtek dide aliyê din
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

  // Aliyê xizmetê pirta cihê xweyî pêncar dike, klijent bi hêvî rêya xizmetê zêde dike
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Destpakirina pêşûpaş, heta ku her du aliyan bigihîjin rewşa Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Herêşa zû-lez û rêzkirî vedike, dinivîse û temam dike
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Aliyê din ji bo nûvebûnê dixe me, parçeya temam derdixe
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

`new(role, cfg, local_port_li, now)` seansa nû çêdike; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` rewşa girêdanê dipirsin.

Deriyê datayê `on_datagram(path_id, &[u8], now)` û bê kopyakirin `on_datagram_bytes(path_id, Bytes, now)` e; vegerandina wê hejmara baytên xerckirî ye. Deriyê derketinê `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` e, an jî `poll_transmit_into` ya `TxSink` bi cihkirina nav bûfera aliyê bixweber. `next_timer(now)` dema wergirtinê ya paşîn dide vegerandin.

Rûberê herêşê: `open_stream(class, ordered)` herêşa nû çêdike, `queue_send` / `queue_send_or_return` dinivîse, `finish_stream` şandina temam dike, `poll_chunk` `Chunk { stream, data, fin }` derdixe, `set_stream_class` dikare li herêsa faal kanala li cih biguhêze.

Datagramên nebawer li astê seansê bi `max_datagram_payload`, `queue_datagram` û `poll_datagram` tên birçûn.

### Birêvebirina Rêyan

`add_path` / `add_path_with_caps` / `add_path_with_meta` rê zêde dike û hejmara rêyê dide vegerandin. `add_path_with_meta` li gorî malbata navnîşanê MTU-yê destpêkê û sînorê lêkolînê hilbijêre: IPv4 ji 1340 baytan destpêke, sînor 1472; IPv6 ji 1200 baytan destpêke, sînor 1452; nîşana çarçoveya mezin digihîje 8972. Bi `MAY_FRAGMENT` ve lêkolîna ber bi jor ve tê derbas kirin; dema parçekirin nayê piştgirîkirin, `on_path_emsgsize` bi sifir RTT sînorê jorîn kêm dike, paşê bi qat û gavên rawestana zû lêkolîna ber bi jor ve tê kirin. Dema pakêtên biçûk normal in lê pakêtên mezin bi domdarî winda dibin, qerebalix diyar dibe; ber 1200 tenê tê kêm kirin û paşê bi berdanê 3, 8, 15, 30 çirkeyan tê nûjenkirin.

- `add_path_at` bi girêdana nû li cih cihê rêya bêfaal digire, rewşa hejmarên pakêtên xetê diparêze.
- `retire_path` / `retire_stale_path` rêya diyarkirî an demdirêj bê bersivê paşguh dike; `free_path_slot_cnt` cihên veqetandî dipirse.
- `rebind_path` piştî guhertina navnîşanê aliyê din nû girêdide; `find_rebind_path` rêya ku dikare were nûgihandinê dibîne.
- `on_path_lost` rêya windakirî nîşan dide; `drain_path` piştî valakirina pakêtên di rê de digire.
- `register_peer_addr` / `is_known_peer` navnîşanên aliyê din ê qebûlkirî diparêze; `observed_addr` / `announce_observed_addr` navnîşanên dîtbar ê NAT birêv dibire.

### Herêş, Tîjbûn û Datagram

`StreamClass` dabeş dike li `Control` (peyv û katalog), `Highspeed` (berhevoka pêşîn) û `Smooth` (paşîn û derengîya biçûk); rêza rêkûpêka `Control > Highspeed > Smooth` e, `Smooth` sînorê binî ji bo parastina xwe ji mêşandinê diparêze. `set_congestion_mode(mode, now)` ji bo hemû rêyên nebawer modê `mpath-cc` diguhêze.

`PathState` dibe `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` diyar dike ku gelo hîn dikare rê dibe qebûber. `CloseReason` di navbera girtina normal, derbasbûna demê, şûrî, xeza protokola, radibûn, nelihevhatina versiyonê û nelihevhatina seansê de cuda dike.

### Dîtbarî

`stats()` `SessionStats` vedigerîne; dihewîne rewş, hejmara seansê, hejmara rêyan, hejmara rêyên faal, pinc û baytên di rê de, leza wergirtinê û leza pacing, `srtt`-ê herî biçûk, derengîya herî zêde ya rêzê, rêjeya windahiyê ya herî xerab, hejmara pakêtên nûvekirî, bûfera wergirtinê û rêzika şandinê.

`path_stat_into(&mut Vec<PathStat>)` nûbûna rêyek-rêyekê pûr dike; qadên wê dihewînin `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` pirsên yek-qadî peyda dikin.

### Şêweya Xetê û FEC

Modulê `wire` serpaketa 11 baytan, çarçoveyên kombar, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` û `PacketKind` bi hev re derdixe; dikare pakêtan ji seansê veqetandî ava bike an kontrol bike.

Modulê `fec` `FecEncoder`, `FecDecoder` û `FecParityFrame` derdixe; di derveyî seansê de sererastkirina pêşîn a parçeyî peyda dike; `fec_group_len` û `fec_parity_cnt` yên `MpConfig` rêjeya paşeroja di nav seansê de kontrol dikin.

### Mîhengkirin

| Qad                                | Nirxa paşerojê | Wate                                |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | MTU ya destpêkê û sînorê jorîn      |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Pincê seansê                        |
| `path_max`                         | 32             | Sînorê rêyan                        |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Derengî û bersivên kêmkirî          |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Zindîgirtin û derbasbûna bêkarî     |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | Koma FEC û hejmara pakêtên kontrolê |
| `cc`                               | paşeroj        | Mîhengkirina kontrola tijîbûna rê   |

## Detayên Pîvandina Lezn

${ ./bench/detail.md }
