# Protokoli ya Uhamishaji Imara wa Njia Nyingi

`MpSession` ni mashine ya hali ya uhamishaji imara wa njia nyingi isiyo na I/O: mkiitaji anaingiza datagram zilizopokelewa na `Instant`, akichukua datagram zilizopo kwa kutumwa. Mshikano wa mikono, eneo la namba ya paketi lenye uhuru kwa kila njia, kutuma upya kwa chaguo ya njia nyingi, usanduzi wa mtiririko na udhibiti wa msisimko hufanyika ndani ya mashine ya hali.

Katika shirika moja unaweza kuchagua chanjo cha mtumishi `Control` / `Highspeed` / `Smooth` kwa kila mtiririko; kila njia hushika chanjo mbili za udhibiti wa msisimko: ya haraka na ya upole; njia zinaweza kuongezwa, kutorushwa, kushindiliana mahali pamoja na kuunganishwa upya, kwa ajili ya kadi nyingi za mtandao, safari na kubadilishana kasoro.

Msingi hautegemei runtime isiyo ya kawaida. Umbo la mstari linarudia [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), algoriti ya msisimko inarudia [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), mzunguko wa asynchroni uone [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) na [hio](https://atomgit.com/net3/hio).

## Utendaji

${ ./bench/overview.md }

## Matumizi na Kiyungo

```rust
//! Onyesha jinsi ya kujenga ndugu mbili za `MpSession` isiyo na runtime kwenye foleni ya mzunguko wa kumbukumbu, na kubadilishana data.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Chukua datagram zilizopo kwa kutumwa kwa zikira hii, zipe ndugu kwa paketi kwa paketi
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

  // Upande wa huduma unaweka mpega ya ndani tayari, mteja huna njia ya upande wa huduma kwa uamuzi wake
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Mshikano wa mikono wa kugongana, hadi pande zote ziingie Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Fungua mtiririko wa haraka wa taratibu, andika na kumaliza
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Eleza ndugu kuunganya upya, chukua sehemu kamili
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

`new(role, cfg, local_port_li, now)` inajenga shirika; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` huchunguza hali ya uunganisho.

Kiingizo cha data ni `on_datagram(path_id, &[u8], now)` na isiyo na kope `on_datagram_bytes(path_id, Bytes, now)`, thamani inayorudishwa ni idadi ya baiti zilizotumiwa. Kituo cha data ni `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, au `poll_transmit_into` ya `TxSink` kuandika mahali pamoja kwenye foleni ya mkiitaji. `next_timer(now)` inarudisha wakati ujao unaohitaji mzunguko.

Kiyungo cha mtiririko: `open_stream(class, ordered)` inajenga mtiririko, `queue_send` / `queue_send_or_return` huandika, `finish_stream` humaliza kutuma, `poll_chunk` huchukua `Chunk { stream, data, fin }`, `set_stream_class` inaweza kubadilisha chanjo mahali pamoja kwa mtiririko wa hai.

Datagram zisizo na uimari wa kiwango cha shirika hushughulikiwa na `max_datagram_payload`, `queue_datagram` na `poll_datagram`.

### Usimamizi wa Njia

`add_path` / `add_path_with_caps` / `add_path_with_meta` huongeza njia na kurudisha namba ya njia. `add_path_with_meta` inachagua MTU ya awali na kiwango cha juu cha uhande kulingana na mwenendo wa maelezo: IPv4 huanzia baiti 1340, kiwango cha juu 1472; IPv6 huanzia baiti 1200, kiwango cha juu 1452; uhande wa kumeya unaweza kufika 8972. Ikiwa `MAY_FRAGMENT` ipo, uhande wa juu huachwa; Ikiwa ushirikiano wa kutengeneza hautumika, `on_path_emsgsize` hupunguza kiwango cha juu bila RTT, kisha kupeleka juu kwa hatua na kumwawa mapema. Paketi ndogo zinaendelea vizuri na paketi kubwa zinapotea mara kwa mara, inadhani ni shimo giza, inapungua hadi 1200 kisha kugeuka kwa sekunde 3, 8, 15, 30.

- `add_path_at` hutumia mstari mpya kushindilia nafasi iliyotorushwa mahali pamoja, huhifadhi hali ya namba ya paketi ya mstari.
- `retire_path` / `retire_stale_path` hutorea njia iliyowekwa au ambayo muda mrefu haijajibu, `free_path_slot_cnt` huchunguza nafasi zinazoweza kurejeshwa.
- `rebind_path` huunganisha upya ndugu baada ya badiliko la maelezo, `find_rebind_path` hatafuta njia inayoweza kuunganishwa upya.
- `on_path_lost` huweka alama ya njia iliyopotea, `drain_path` hufunga baada ya kutoa paketi zilizokwenda.
- `register_peer_addr` / `is_known_peer` huhakikisha maelezo ya ndugu yanayokubalika, `observed_addr` / `announce_observed_addr` hushughulikia maelezo yaliyoonekana ya NAT.

### Mtiririko, Msisimko na Datagram

`StreamClass` inagawanywa katika `Control` (alama na saruisha), `Highspeed` (mfululizo wa mbele) na `Smooth` (mandhari na udato mdogo); mpangilio wa usanduzi ni `Control > Highspeed > Smooth`, `Smooth` haweka chini kwa kuzuia ukame. `set_congestion_mode(mode, now)` hubadilisha hali ya `mpath-cc` kwa njia zote zisizo imara.

`PathState` ni `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` huamua ikiwa bado inaweza kubeba trafiki. `CloseReason` inatofautisha kufunga kwa kawaida, kupita wakati, kibagura, makosa ya protokoli, kutolengwa, tofauti ya toleo na tofauti ya shirika.

### Kufuatilia

`stats()` inarudisha `SessionStats`, ikiwa na hali, namba ya shirika, idadi ya njia, idadi ya njia hai, dirisho na baiti zilizotumwa, kasi ya kutoa na kasi ya kudhibiti, `srtt` ndogo, suba ya foleni kubwa, kiwango cha upotezaji mbaya, idadi ya paketi zilizopigwa upya, foleni ya kupokea na foleni ya kutuma.

`path_stat_into(&mut Vec<PathStat>)` hunua picha za njia kwa njia, vizungu ni `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` hutoa uchunguzi wa kitu kimoja.

### Umbo la Mstari na FEC

Moduli ya `wire` inatoa kichwa cha paketi cha baiti 11, safu zinazochanganyika, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` na aina nyingine za `PacketKind`; inaweza kujenga au kuchunguza paketi bila shirika.

Moduli ya `fec` inatoa `FecEncoder`, `FecDecoder` na `FecParityFrame`, kutoa kusahihisha makosa mbele kwa vifurufuru nje ya shirika; `fec_group_len` na `fec_parity_cnt` ya `MpConfig` hudhibiti uwiano wa chaguo-msingi ndani ya shirika.

### Muundo

| Uchunguzi                          | Thamani ya Chaguo-msingi | Maana                                              |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472              | MTU ya awali na kiwango cha juu                    |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB           | Dirisho la shirika                                 |
| `path_max`                         | 32                       | Kiwango cha juu cha njia                           |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16                | Suba na kuthibitisha kwa kasi ya chini             |
| `keepalive` / `idle_timeout`       | 15 s / 60 s              | Kuhakikisha maisha na kupita wakati wa utulivu     |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                    | Uhusianishaji wa FEC na idadi ya paketi za uhakiki |
| `cc`                               | Chaguo-msingi            | Muundo wa udhibiti wa msisimko wa njia             |

## Maelezo ya Kipimo cha Utendaji

${ ./bench/detail.md }
