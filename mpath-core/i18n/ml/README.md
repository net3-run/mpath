# മൾട്ടി-പാത്ത് വിശ്വസനീയ ട്രാൻസ്പോർട്ട് പ്രോട്ടോകോൾ

`MpSession` I/O ഇല്ലാത്ത മൾട്ടി-പാത്ത് വിശ്വസനീയ ട്രാൻസ്പോർട്ട് സ്റ്റേറ്റ് മെഷീൻ ആണ്: കോളർ റിസീവ് ചെയ്ത ഡാറ്റാഗ്രാമുകളും `Instant` ഉം നൽകി, പാകേണ്ട ഡാറ്റാഗ്രാമുകൾ പുറത്തുതുന്നു. ഹാൻഡ്ഷേക്ക്, ഓരോ പാത്തിനും സ്വന്തം പാക്കറ്റ്-നമ്പർ സ്പേസ്, ക്രോസ്-പാത്ത് സെലക്റ്റീവ് റീട്രാൻസ്മിഷൻ, സ്ട്രീം ഷെഡ്യൂലിംഗും കോൺജെസ്റ്റൻ കൺട്രോളും ഈ സ്റ്റേറ്റ് മെഷീനിൽ തന്നെ പൂർത്തിയാക്കുന്നു.

ഒരേ സെഷനിൽ സ്ട്രീം അനുസരിച്ച് `Control` / `Highspeed` / `Smooth` സെൻഡ് ചാനൽ തിരഞ്ഞെടുക്കാം; ഓരോ പാത്ത്-ഉം ഹൈ-സ്പീഡും സ്മൂത്ത് ഉം ആയി രണ്ട് കോൺജെസ്റ്റൻ കൺട്രോൾ ചാനലുകൾ നിലനിർത്തുന്നു; പാത്തുകൾ ചേർക്കാൻ, റിട്ടയർ ചെയ്യാൻ, ഇൻ-പ്ലേസ് ടേകോവറും റീബൈൻഡും ചെയ്യാനാകും — മൾട്ടി-നെറ്റ്‌വർക്ക് ആഡാപ്റ്ററുകൾ, റോമിംഗും ഫെയ്ൽ‌ഓവറും ഇതിന് ഉപയോഗിക്കുന്നു.

കോർ അസിൻക് ക്ലോക്ക് റൺടൈമിൽ ആശ്രയിക്കുന്നില്ല. വയർ ഫോർമാറ്റ് [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) റീയൂസ് ചെയ്യുന്നു, കോൺജെസ്റ്റൻ അൽഗോരിതം [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) റീയൂസ് ചെയ്യുന്നു, അസിൻക് ഡ്രൈവ് [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ഉം [hio](https://atomgit.com/net3/hio) ഉം കാണുക.

## പ്രകടനം

${ ./bench/overview.md }

## ഉപയോഗവും ഇന്റർഫേസും

```rust
//! ഇൻമെമറി ലൂപ്ബാക്ക് ക്യൂവിൽ റൺടൈം ഇല്ലാത്ത രണ്ട് `MpSession` പിറകൾ സ്ഥാപിച്ച് ഡാറ്റ പകരംമാറ്റം നടത്തുന്ന ഡെമോ.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // ഈ റൗണ്ടിൽ പാകേണ്ട ഡാറ്റാഗ്രാമുകൾ എടുത്ത്, പാക്കറ്റ്-ബൈ-പാക്കറ്റ് പിർ-ന് നൽകുക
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

  // സർവർ ലോക്കൽ പോർട്ട് മുൻകരുതൽ ചെയ്യുന്നു; ക്ലയന്റ് സർവർ പാത്ത് ആക്ടിവ്‌ലി ചേർക്കുന്നു
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // റൗണ്ട്-ട്രിപ്പ് ഹാൻഡ്ഷേക്ക്, ഇരുപിറകളും Active-ൽ പ്രവേശിക്കുന്നത് വരെ
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // ഹൈ-സ്പീഡ് ഓർഡേർഡ് സ്ട്രീം തുറന്ന്, റൈറ്റ് ചെയ്ത് അവസാനിപ്പിക്കുക
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // പിർ റീകൺസ്റ്റ്രക്ഷൻ ഡ്രൈവ് ചെയ്ത്, പൂർണ്ണ ചങ്ക് എടുക്കുക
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

`new(role, cfg, local_port_li, now)` സെഷൻ സൃഷ്ടിക്കുന്നു; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` എന്നിവയിൽ കണക്ഷൻ സ്റ്റേറ്റ് ചോദിക്കാം.

ഡാറ്റ ഇൻപുട്ട്: `on_datagram(path_id, &[u8], now)` ഉം സീറോ-കോപ്പി `on_datagram_bytes(path_id, Bytes, now)` ഉം; റിട്ടേൺ വാല്യൂ ഉപയോഗിച്ച ബൈറ്റ് സംഖ്യ. ഡാറ്റ ഔട്ട്പുട്ട്: `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, അല്ലെങ്കിൽ `TxSink`-ിന്റെ `poll_transmit_into` വഴി കോളർ ബഫർ പൂളിലേക്ക് ഇൻ-പ്ലേസ് റൈറ്റ്. `next_timer(now)` അടുത്ത ഡ്രൈവ് ചെയ്യാൻ വേണ്ട സമയം നൽകുന്നു.

സ്ട്രീം ഇന്റർഫേസ്: `open_stream(class, ordered)` സ്ട്രീം സൃഷ്ടിക്കുന്നു, `queue_send` / `queue_send_or_return` റൈറ്റ് ചെയ്യുന്നു, `finish_stream` സെൻഡ് അവസാനിപ്പിക്കുന്നു, `poll_chunk`-ൽ `Chunk { stream, data, fin }` എടുക്കുന്നു, `set_stream_class` അക്ടീവ് സ്ട്രീമിന് ചാനൽ ഇൻ-പ്ലേസ് മാറ്റാൻ ഉപയോഗിക്കുന്നു.

സെഷൻ-ലെവൽ അൺറിലയബിൾ ഡാറ്റാഗ്രാമുകൾ `max_datagram_payload`, `queue_datagram` ഉം `poll_datagram` ഉം പ്രോസസ് ചെയ്യുന്നു.

### പാത്ത് മാനേജ്‌മെന്റ്

`add_path` / `add_path_with_caps` / `add_path_with_meta` പാത്ത് ചേർത്ത് പാത്ത് നമ്പർ നൽകുന്നു. `add_path_with_meta` അഡ്രസ് ഫാമിലി അനുസരിച്ച് ഇനിഷ്യൽ MTUവും പ്രോബ് സീലും തിരഞ്ഞെടുക്കുന്നു: IPv4 1340 ബൈറ്റ് മുതൽ, സീൽ 1472; IPv6 1200 ബൈറ്റ് മുതൽ, സീൽ 1452; ജയന്റ് ഫ്രേം ഹിന്റ് 8972 വരെ. `MAY_FRAGMENT` ഉണ്ടെങ്കിൽ അപ്പർ പ്രോബ് ചുരുക്കുന്നു; ഫ്രാഗ്മെന്റേഷൻ സപ്പോർട്ട് ഇല്ലെങ്കിൽ `on_path_emsgsize` സീറോ RTT-ൽ അപ്പർ ബൗണ്ട് നേർച്ച ചെയ്യുന്നു, അതിനു ശേഷം പ്ലാറ്റോയും ഏർലി സ്റ്റോപ്പിംഗും ഉപയോഗിച്ച് അപ്പർ പ്രോബ് ചെയ്യുന്നു. ചെറിയ പാക്കറ്റുകൾ സാധാരണമാണെങ്കിലും വലിയ പാക്കറ്റുകൾ തുടർച്ചയായി നഷ്ടപ്പെടുകയാണെങ്കിൽ ബ്ലാക്ക്‌ഹോൾ നിർണയിച്ച് 1200-ലേക്ക് റിഡ്യൂസ് ചെയ്ത്, 3, 8, 15, 30 സെക്കൻഡ് ബാക്ക്ഓഫ് റീ-പ്രോബ് ചെയ്യുന്നു.

- `add_path_at` പുതിയ ലിങ്കിൽ റിട്ടയർഡ് സ്ലോട്ട് ഇൻ-പ്ലേസ് ടേകോവർ ചെയ്യുന്നു, ലൈൻ പാക്കറ്റ്-നമ്പർ സ്റ്റേറ്റ് സംരക്ഷിക്കുന്നു.
- `retire_path` / `retire_stale_path` നിർദ്ദിഷ്ട അല്ലെങ്കിൽ ദീർഘകാലം പ്രതികരിക്കാത്ത പാത്ത് റിട്ടയർ ചെയ്യുന്നു; `free_path_slot_cnt` റീക്ലേം ചെയ്യാവുന്ന സ്ലോട്ടുകൾ ചോദിക്കുന്നു.
- `rebind_path` അഡ്രസ് മാറ്റത്തിന് ശേഷം പിർ-ന് റീബൈൻഡ് ചെയ്യുന്നു; `find_rebind_path` റീബൈൻഡ് ചെയ്യാവുന്ന പാത്ത് തിരയുന്നു.
- `on_path_lost` പാത്ത് ലോസ് ചെയ്തത് ഫ്ലാഗ് ചെയ്യുന്നു; `drain_path` ഇൻ-ഫ്ലൈറ്റ് പാക്കറ്റുകൾ ഡ്രെയിൻ ചെയ്ത ശേഷം ക്ലോസ് ചെയ്യുന്നു.
- `register_peer_addr` / `is_known_peer` അംഗീകരിക്കാവുന്ന പിർ-അഡ്രസുകൾ മെയിന്റൈൻ ചെയ്യുന്നു; `observed_addr` / `announce_observed_addr` NAT ഓബ്സേവ്ഡ് അഡ്രസ് ഹാൻഡിൽ ചെയ്യുന്നു.

### സ്ട്രീമുകൾ, കോൺജെസ്റ്റനും ഡാറ്റാഗ്രാമുകളും

`StreamClass`: `Control` (സിഗ്നലിംഗും ഡയറക്ടറിയും), `Highspeed` (ഫ്രണ്ട്-ഇൻഡ് ബാച്ച്), `Smooth` (ബാക്ക്-ഇൻഡും ലോ-ലേറ്റെൻസും); ഷെഡ്യൂലിംഗ് ഓർഡർ: `Control > Highspeed > Smooth`, `Smooth`-ൽ സ്റ്റാർവേഷൻ-പ്രൊട്ടക്ഷൻ മിനിമം സംരക്ഷിക്കുന്നു. `set_congestion_mode(mode, now)` എല്ലാ അൺറിലയബിൾ പാത്തുകളിലും `mpath-cc` മോഡ് മാറ്റുന്നു.

`PathState`: `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` ട്രാഫിക് കൈകാര്യം ചെയ്യാൻ സാധിക്കുമോ എന്ന് പരിശോധിക്കുന്നു. `CloseReason` നോർമൽ ക്ലോസ്, ടൈംഔട്ട്, ബസി, പ്രോട്ടോകോൾ എറർ, റിജക്ട്, വേരിയന്റ് മിസ്‌മാച്ച്, സെഷൻ മിസ്‌മാച്ച് തമ്മിൽ വേർതിരിക്കുന്നു.

### ഓബ്സർവബിലിറ്റി

`stats()` `SessionStats` നൽകുന്നു — സ്റ്റേറ്റ്, സെഷൻ നമ്പർ, പാത്ത് കൗണ്ട്, അക്ടീവ് പാത്ത് കൗണ്ട്, വിൻഡോവും ഇൻ-ഫ്ലൈറ്റ് ബൈറ്റുകളും, ഡെലിവറി റേറ്റും പേസിംഗ് റേറ്റും, മിനിമം `srtt`, മാക്സിമം ക്യൂഇംഗ് ലേറ്റെൻസി, ഏറ്റവും മോശം ലോസ് റേറ്റ്, റീട്രാൻസ്മിറ്റ് പാക്കറ്റ് കൗണ്ട്, റിസീവ് ബഫറും സെൻഡ് ക്യൂയും.

`path_stat_into(&mut Vec<PathStat>)` പാത്ത്-ബൈ-പാത്ത് സ്നാപ്പ്‌ഷോട്ട് ഫിൽ ചെയ്യുന്നു; ഫീൽഡുകൾ: `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` സിംഗിൾ-ഐടെം ക്വറി നൽകുന്നു.

### വയർ ഫോർമാറ്റും FEC

`wire` മൊഡ്യൂൾ 11-ബൈറ്റ് പാക്കറ്റ് ഹെഡർ, കമ്പോസിബിൾ ഫ്രെയിമുകൾ, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason`, `PacketKind` തുടങ്ങിയ ടൈപ്പുകൾ എക്സ്‌പോർട്ട് ചെയ്യുന്നു; സെഷനിൽ നിന്ന് വേർപെട്ട് പാക്കറ്റുകൾ നിർമ്മിക്കാനോ പരിശോധിക്കാനോ ഇത് ഉപയോഗിക്കാം.

`fec` മൊഡ്യൂൾ `FecEncoder`, `FecDecoder`, `FecParityFrame` എക്സ്‌പോർട്ട് ചെയ്യുന്നു; സെഷൻ പുറത്ത് ഗ്രൂപ്പ്ഡ് ഫോർവേർഡ് എറർ കറക്ഷൻ നൽകുന്നു. `MpConfig`-ിന്റെ `fec_group_len` ഉം `fec_parity_cnt` ഉം സെഷനിലെ ഡിഫോൾട്ട് റേഷ്യോ കൺട്രോൾ ചെയ്യുന്നു.

### കോൺഫിഗറേഷൻ

| ഫീൽഡ്                              | ഡിഫോൾട്ട് വാല്യൂ | അർത്ഥം                                   |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472      | ഇനിഷ്യലും മാക്സിമം MTU                   |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB   | സെഷൻ വിൻഡോ                               |
| `path_max`                         | 32               | പാത്ത് മാക്സിമം                          |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16        | ഡെലേയും ഫ്രീക്വൻസി-റീഡക്ഷൻ ACK           |
| `keepalive` / `idle_timeout`       | 15 s / 60 s      | കീപ്പ്അലൈവും ഐഡിൾ ടൈംഔട്ടും              |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0            | FEC ഗ്രൂപ്പും പാരിറ്റി പാക്കറ്റ് കൗണ്ടും |
| `cc`                               | ഡിഫോൾട്ട്        | പാത്ത് കോൺജെസ്റ്റൻ കൺട്രോൾ കോൺഫിഗ്       |

## പ്രകടന മൂല്യനിർണയ വിശദാംശങ്ങൾ

${ ./bench/detail.md }
