# Protokol ng Maaasahang Multipath Transport

Ang `MpSession` ay isang state machine ng maaasahang multipath transport na walang I/O: ipinapasa ng caller ang mga natanggap na datagram at `Instant`, at kinukuha ang mga datagram na ipapadala. Ang handshake, hiwalay na packet-number space sa bawat path, selective retransmission sa iba't ibang path, stream scheduling, at congestion control ay ginagawa lahat sa loob ng state machine.

Maaaring pumili ang iisang session ng channel ng pagpapadala na `Control` / `Highspeed` / `Smooth` ayon sa stream; dalawang channel ng congestion control, ang high-speed at smooth, ang pinananatili sa bawat path. Maaaring magdagdag, mag-retire, in-place na tumakeover, at mag-rebind ang mga path para sa maraming NIC, roaming, at failover.

Hindi umaasa ang core sa asynchronous runtime. Muling ginagamit ng wire format ang [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), muling ginagamit ng mga congestion algorithm ang [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), at para sa mga asynchronous driver, tingnan ang [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) at [hio](https://atomgit.com/net3/hio).

## Pagganap

${ ./bench/overview.md }

## Paggamit at Mga Interface

```rust
//! Ipinapakita ng halimbawa ang pagtatatag ng dalawang `MpSession` peer na walang runtime sa isang in-memory loopback queue, at ang pagpapalitan ng data sa pagitan ng mga ito.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Kunin ang mga datagram na ipapadala sa round na ito, at ibigay ang bawat packet sa peer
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

  // Paunang itinatakda ng server ang local port nito, at aktibong idinaragdag ng client ang path ng server
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Mag-handshake nang pabalik-balik hanggang maging Active ang magkabilang panig
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Magbukas ng high-speed ordered stream, magsulat, at tapusin ito
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // I-drive ang peer upang mag-reassemble, at kunin ang kumpletong chunk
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

Lumilikha ang `new(role, cfg, local_port_li, now)` ng session; sinusuri ng `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, at `peer_mtu` ang estado ng koneksyon.

Ang mga entry point ng data ay `on_datagram(path_id, &[u8], now)` at ang zero-copy na `on_datagram_bytes(path_id, Bytes, now)`, at ang return value ay ang bilang ng mga na-consume na byte. Ang output ng data ay `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, o maaaring gamitin ang `poll_transmit_into` ng `TxSink` upang direktang magsulat sa buffer pool ng caller. Ibinabalik ng `next_timer(now)` ang susunod na sandaling kailangang i-drive.

Mga interface ng stream: lumilikha ang `open_stream(class, ordered)` ng stream, nagsusulat ang `queue_send` / `queue_send_or_return`, tinatapos ng `finish_stream` ang pagpapadala, kinukuha ng `poll_chunk` ang `Chunk { stream, data, fin }`, at maaaring in-place na palitan ng `set_stream_class` ang channel ng isang aktibong stream.

Pinangangasiwaan ng `max_datagram_payload`, `queue_datagram`, at `poll_datagram` ang mga unreliable datagram sa antas ng session.

### Pamamahala ng Path

Nagdaragdag ang `add_path` / `add_path_with_caps` / `add_path_with_meta` ng path at ibinabalik ang numero ng path. Pinipili ng `add_path_with_meta` ang paunang MTU at limitasyon sa probing ayon sa address family: nagsisimula ang IPv4 sa 1340 byte at may limitasyong 1472, nagsisimula ang IPv6 sa 1200 byte at may limitasyong 1452, at maaaring umabot sa 8972 kapag may hint ng jumbo frame. Kapag may `MAY_FRAGMENT`, nilalaktawan ang pataas na probing; kapag sinusuportahan ang non-fragmentation, pinapaliit ng `on_path_emsgsize` ang upper bound sa zero RTT, pagkatapos ay nagpo-probe pataas gamit ang mga hakbang batay sa plateau at early stopping. Kapag normal ang maliliit na packet ngunit tuloy-tuloy ang pagkawala ng malalaking packet, itinuturing itong black hole; ibinabalik sa 1200 at muling nagpo-probe na may backoff na 3, 8, 15, at 30 segundo.

- Ginagamit ng `add_path_at` ang bagong link upang in-place na i-takeover ang retired slot, habang pinapanatili ang wire packet-number state.
- Ire-retire ng `retire_path` / `retire_stale_path` ang tinukoy na path o path na matagal nang walang tugon; itinatanong ng `free_path_slot_cnt` ang mga slot na maaaring gamitin muli.
- Nagra-rebind ang `rebind_path` sa peer pagkatapos magbago ang address, at hinahanap ng `find_rebind_path` ang path na maaaring i-rebind.
- Minamarkahan ng `on_path_lost` ang path bilang nawala, at isinasara ng `drain_path` pagkatapos ma-drain ang mga in-flight packet.
- Pinapanatili ng `register_peer_addr` / `is_known_peer` ang mga katanggap-tanggap na address ng peer, at pinangangasiwaan ng `observed_addr` / `announce_observed_addr` ang mga observed address ng NAT.

### Mga Stream, Congestion, at Datagram

Ang `StreamClass` ay may `Control` (signaling at direktoryo), `Highspeed` (bulk transfer sa foreground), at `Smooth` (background at low-latency); ang pagkakasunud-sunod ng scheduling ay `Control > Highspeed > Smooth`, at may inilaang minimum ang `Smooth` upang maiwasan ang starvation. Ipinapalit ng `set_congestion_mode(mode, now)` ang mode ng `mpath-cc` sa lahat ng unreliable na path.

Ang `PathState` ay may `Probe`, `Active`, `Standby`, `Draining`, at `Closed`; tinutukoy ng `is_live` kung maaari pa rin nitong dalhin ang trapiko. Ipinag-iiba ng `CloseReason` ang normal na pagsasara, timeout, busy, protocol error, rejection, hindi pagtugma ng bersyon, hindi pagtugma ng session, at iba pa.

### Observability

Ibinabalik ng `stats()` ang `SessionStats`, na naglalaman ng estado, numero ng session, bilang ng path, bilang ng aktibong path, mga window at in-flight byte, delivery rate at pacing rate, pinakamababang `srtt`, pinakamataas na queueing delay, pinakamasamang packet loss rate, bilang ng mga na-retransmit na packet, receive buffer, at send queue.

Pinupunan ng `path_stat_into(&mut Vec<PathStat>)` ang snapshot ng bawat path, na may mga field na `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, at `mtu`. Nagbibigay ang `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, at `path_rx_byte` ng mga indibidwal na query.

### Wire Format at FEC

Iine-export ng module na `wire` ang 11-byte na packet header, mga composable na frame, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason`, `PacketKind`, at iba pang tipo, upang makabuo o makasuri ng mga packet nang hiwalay sa session.

Iine-export ng module na `fec` ang `FecEncoder`, `FecDecoder`, at `FecParityFrame`, na nagbibigay ng forward error correction batay sa grupo sa labas ng session; kinokontrol ng `fec_group_len` at `fec_parity_cnt` ng `MpConfig` ang default na proporsyon sa loob ng session.

### Konpigurasyon

| Field                              | Default        | Kahulugan                                        |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Paunang MTU at pinakamataas na MTU               |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Window ng session                                |
| `path_max`                         | 32             | Pinakamataas na bilang ng path                   |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Pag-antala at pagbaba ng dalas ng acknowledgment |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Keepalive at idle timeout                        |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | Pag-grupo ng FEC at bilang ng parity packet      |
| `cc`                               | Default        | Konpigurasyon ng congestion control ng path      |

## Mga Detalye ng Pagsusuri ng Pagganap

${ ./bench/detail.md }
