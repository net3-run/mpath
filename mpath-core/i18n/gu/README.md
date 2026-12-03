# મલ્ટી-પાથ વિશ્વસનીય ટ્રાન્સફર પ્રોટોકોલ

`MpSession` I/O-રહિત મલ્ટી-પાથ વિશ્વસનીય ટ્રાન્સફર સ્ટેટ મશીન છે: કૉલરે પ્રાપ્ત ડેટાગ્રામ અને `Instant` પાછળ મૂકે, મોકલવાના ડેટાગ્રામ બહાર લે. હેન્ડશેક, દરેક પાથની સ્વતંત્ર પેકેટ-નંબર સ્પેસ, ક્રોસ-પાથ સિલેક્ટિવ રિટ્રાન્સમિશન, સ્ટ્રીમ સ્કેજ્યુલિંગ અને કોન્જેસ્ટન કંટ્રોલ બધાં સ્ટેટ મશીનમાં પૂર્ણ થાય.

એ જ સેશનમાં સ્ટ્રીમ પ્રમાણે `Control` / `Highspeed` / `Smooth` ટ્રાન્સમિશન ચેનલ પસંદ કરી શકાય, દરેક પાથ પર હાઈસ્પીડ અને સ્મૂથ બે કોન્જેસ્ટન કંટ્રોલ ચેનલ જાળવવામાં આવે; પાથ ઉમેરે, રિટાયર, in-place એકિવેટ અને રી-બાઈન્ડ થઈ શકે, જે મલ્ટી-NIC, રોમિંગ અને ફૉલ્ટ-સ્વીચિંગ માટે વપરાય.

કોરે એસિંક રનટાઇમ પર આધાર રાખતું નથી. વાયર ફોર્મેટ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ફરી વાપરે, કોન્જેસ્ટન અલ્ગોરિધમ [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) ફરી વાપરે, એસિંક ડ્રાઇવિંગ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) અને [hio](https://atomgit.com/net3/hio) માં જુઓ.

## પ્રદર્શન

${ ./bench/overview.md }

## વપરાશ અને ઇન્ટરફેસ

```rust
//! ઇન-મેમરી લૂપબૅક કિયૂ પર બે runtime-રહિત `MpSession` peer સ્થાપિત કરવાનું અને ડેટા બદલવાનું દેખાવકારક.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // મોકલવાના ડેટાગ્રામ બહાર લે, દરેક પેકેટ peerને આપો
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

  // સર્વરે લોકાલ પોર્ટ અગ્રે નક્કી કરે, ક્લાયન્ટ સક્રિય રીતે સર્વર પાથ ઉમેરે
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // રાઉન્ડ-ટ્રાવલ હેન્ડશેક, સુધી બંને Activeમાં પધારે
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // હાઈસ્પીડ ઓર્ડરેડ સ્ટ્રીમ ખોલો, લખો અને પૂર્ણ કરો
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // peerનું રિએસેમ્બલી ડ્રાઇવ કરો, સંપૂર્ણ ચંક બહાર લો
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

`new(role, cfg, local_port_li, now)` થી સેશન બનાવો; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` થી કનેક્શન સ્થિતિ તપાસો.

ડેટા ઇનપુટ `on_datagram(path_id, &[u8], now)` અને zero-copy `on_datagram_bytes(path_id, Bytes, now)` છે, રિટર્ન વેલ્યુ સેવામાં લેવાના બાઇટ્સની સંખ્યા છે. ડેટા આઉટપુટ `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` છે, અથવા `TxSink` ના `poll_transmit_into` વડે કૉલરની બફર પૂલમાં in-place લખો. `next_timer(now)` આગળની ડ્રાઇવિંગ જરૂર પડે એ સમય પાછારે.

સ્ટ્રીમ ઇન્ટરફેસ: `open_stream(class, ordered)` થી સ્ટ્રીમ બનાવો, `queue_send` / `queue_send_or_return` થી લખો, `finish_stream` થી મોકલો પૂર્ણ કરો, `poll_chunk` થી `Chunk { stream, data, fin }` બહાર લો, `set_stream_class` વડે સક્રિય સ્ટ્રીમ પર in-place ચેનલ બદલો.

સેશન-સ્તરના non-reliable ડેટાગ્રામ `max_datagram_payload`, `queue_datagram` અને `poll_datagram` થી સંભાળવામાં આવે.

### પાથ મેનેજમેન્ટ

`add_path` / `add_path_with_caps` / `add_path_with_meta` થી પાથ ઉમેરો અને પાથ નંબર પાછારો. `add_path_with_meta` આધાર-પરિવાર પ્રમાણે પ્રારંભિક MTU અને પ્રોબ ઉપરિમ પસંદ કરે: IPv4 1340 બાઇટથી શરૂ, ઉપરિમ 1472, IPv6 1200 બાઇટથી શરૂ, ઉપરિમ 1452, જાયન્ટ-ફ્રેમ ટિપ 8972 સુધી. `MAY_FRAGMENT` સાથે ઉપરની પ્રોબ સ્કિપ થાય; ફ્રાગમેન્ટેશન-રહિત સપોર્ટ હોય તો `on_path_emsgsize` વડે 0 RTTમાં ઉપરિમ ઘટાડાય, પછી સ્ટેજ અને ઈયર-સ્ટોપ સ્ટેપે ઉપરની પ્રોબ થાય. નાના પેકેટ સામાન્ય પણ મોટા પેકેટ નિરંતર ખોવાય તો બ્લેકહોલ શોધાય, 1200 પર પાછું ઘટાડી 3, 8, 15, 30 સેકન્ડ backoff વડે ફરી પ્રોબ થાય.

- `add_path_at` નવી લિંક વડે રિટાયરેડ સ્લૉટ in-place એકિવેટ કરે, લાઇન પેકેટ-નંબર સ્થિતિ રાખે.
- `retire_path` / `retire_stale_path` થી નિયક્ત કે લાંબા સમયથી પ્રતિસાદ-રહિત પાથ રિટાયર કરો, `free_path_slot_cnt` થી પુનઃપ્રાપ્ય સ્લૉટ તપાસો.
- `rebind_path` આધાર બદલાયા પછી peerને રી-બાઈન્ડ કરે, `find_rebind_path` રી-બાઈન્ડ-યોગ્ય પાથ શોધે.
- `on_path_lost` પાથ ગુમાવ્યું નામ આપે, `drain_path` in-flight પેકેટ ખાલી થયા પછી બંધ કરે.
- `register_peer_addr` / `is_known_peer` સ્વીકાર્ય peer આધાર જાળવે, `observed_addr` / `announce_observed_addr` NAT ઓબ્ઝર્વ્ડ આધાર સંભાળે.

### સ્ટ્રીમ, કોન્જેસ્ટન અને ડેટાગ્રામ

`StreamClass` માં `Control` (સિગ્નલિંગ અને ડાયરેક્ટરી), `Highspeed` (ફોરગ્રાઉન્ટ બેચ) અને `Smooth` (બેકગ્રાઉન્ટ અને નીચી લેટન્સી); સ્કેજ્યુલિંગ ક્રમ `Control > Highspeed > Smooth`, `Smooth` ને સ્ટાર્વિશન-રહિત નીચ્ચમર્યાદા રાખવામાં આવે. `set_congestion_mode(mode, now)` બધા non-reliable પાથ પર `mpath-cc` મોડ બદલે.

`PathState` `Probe`, `Active`, `Standby`, `Draining`, `Closed` છે, `is_live` વડે traffic ક્ષમતા જુઓ. `CloseReason` સામાન્ય close, timeout, busy, પ્રોટોકોલ ભૂલ, reject, version mismatch અને સેશન mismatch વચ્ચે ઓળખ કરે.

### ઓબ્ઝર્વેબિલિટી

`stats()` `SessionStats` પાછારે, જેમાં સ્થિતિ, સેશન નંબર, પાથ સંખ્યા, સક્રિય પાથ સંખ્યા, વિન્ડો અને in-flight બાઇટ, ડિલિવરી રેટ અને pacing રેટ, ન્યૂનતમ `srtt`, વધુમાં વધુ ક્વ્યૂઈંગ ડેલી, ઘણી ખરાબ લોસ રેટ, રિટ્રાન્સમિટ પેકેટ સંખ્યા, RX બફર અને TX કિયૂ.

`path_stat_into(&mut Vec<PathStat>)` per-path snapshot ભરે, ફીલ્ડમાં `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` છે. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` single-item query આપે.

### વાયર ફોર્મેટ અને FEC

`wire` module 11-બાઇટ પેકેટ હેડર, composition-capable ફ્રેમ, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` અને `PacketKind` જેવા types export કરે, સેશન-બાહાર ડેટાપેકેટ બનાવવા કે તપાસવા માટે.

`fec` module `FecEncoder`, `FecDecoder` અને `FecParityFrame` export કરે, સેશન બહાર per-group forward error correction; `MpConfig` ના `fec_group_len` અને `fec_parity_cnt` સેશન-આંતરિક ડિફૉલ્ટ ગુણોત્તર નિયંત્રિત કરે.

### કન્ફિગરેશન

| ફીલ્ડ                              | ડિફૉલ્ટ વેલ્યુ | અર્થ                              |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | પ્રારંભિક અને ઉપરિમ MTU           |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | સેશન વિન્ડો                       |
| `path_max`                         | 32             | પાથ ઉપરિમ                         |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ડેલી અને ડાયુટેશન ACK             |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | કીપ-આલિવ અને idle timeout         |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC ગ્રૂપ અને પારિટી પેકેટ સંખ્યા |
| `cc`                               | ડિફૉલ્ટ        | પાથ કોન્જેસ્ટન કંટ્રોલ કન્ફિગ     |

## પ્રદર્શન મૂલ્યાંકન વિગત

${ ./bench/detail.md }
