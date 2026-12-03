# Բազմապաթային ավտար փոխանցման արշավում

`MpSession`-ը առանց I/O-ի բազմապաթային ավտար փոխանցման վիճակային մեխանիզմ է։ Կոչողը ստացած դատագրամներն ու `Instant`-ը մուտքագրում է և հետ վերապտում է անվանումը։ Ձայնասերը, յուրաքանչյուր պաթի առանձին փաթեթների համարների տարածքը, պաթերի միջև ընտրովի վերապտումը, հոսքի ընկերացումը և կաշալի վերահսկումը բոլորը կատարվում են վիճակային մեխանիզմի ներսում։

Նույն սեսիան հոսքի համար կարող է ընտրել `Control` / `Highspeed` / `Smooth` ուղարձման ընտանիք։ Յուրաքանչյուր պաթի համար պահվում են առատար և մեխավոր կաշալի վերահսկման երկու ընտանիք։ Պաթը կարող է ավելացվել, վերացվել, տեղում ստանալ և վերընդատվել՝ մի շատ ցանցի մեքենա, շարժում և խափանման փոխարինումների համար։

Հիմնական մասը անկարգ աշխատաժամանակից չի կախվում։ Ճիգի կարգավորումը կրկնօգտագործվում է [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ից, կաշալի ալգորիթմը՝ [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc)-ից, իսկ անկարգ շարժիչը՝ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)-ից և [hio](https://atomgit.com/net3/hio)-ից։

## Գործնական

${ ./bench/overview.md }

## Օգտագործում և ինտերֆեյս

```rust
//! Արդյունավետ է՝ հիշողության փական շարժիչի վրա կարգավորել երկու առանց աշխատաժամանակի `MpSession` հակառակ կողմեր և տվյալներ փոխանցել։

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Այս փուլի անվանումը հետ վերապտել, փաթեթ առաջ փոխանցել հակառակ կողմին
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

  // Սերվերը նախադիր տեղական պորտ, հաճախորդն ակտիվ ավելացնում է սերվերի պաթը
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Դարձյալ ձայնասեր, մինչև երկուսը մուտք գործեն Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Բացել առատար կարգավորված հոսք, գրել և ավարտել
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Շարժել հակառակ կողմի վերակազմումը, հետ վերապտել ամբողջական բաղկ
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

`new(role, cfg, local_port_li, now)`-ը ստեղծում է սեսիա։ `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu`-ը խնդրում են կապի վիճակը։

Տվյալների մուտքը `on_datagram(path_id, &[u8], now)`-ն է և զրոյական պատճենման `on_datagram_bytes(path_id, Bytes, now)`-ը, վերադարձվող արժեքը ծախսված բայթերի թիվն է։ Տվյալների ելքը `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`-ն է, կամ `TxSink`-ի `poll_transmit_into`-ն՝ տեղում գրելով կոչողի բուֆերային լավակ։ `next_timer(now)`-ը վերադարձնում է հաջորդ շարժի պահը։

Հոսքի ինտերֆեյս. `open_stream(class, ordered)`-ը ստեղծում է հոսք, `queue_send` / `queue_send_or_return`-ը գրում է, `finish_stream`-ը ավարտում է ուղարձումը, `poll_chunk`-ը հետ վերապտում է `Chunk { stream, data, fin }`, `set_stream_class`-ը կարող է ակտիվ հոսքի համար տեղում փոխել ընտանիքը։

Սեսիայական ավտար չհասնող դատագրամները մշակվում են `max_datagram_payload`, `queue_datagram` և `poll_datagram`-ով։

### Պաթերի կառավարում

`add_path` / `add_path_with_caps` / `add_path_with_meta`-ը ավելացնում են պաթ և վերադարձնում պաթի համարը։ `add_path_with_meta`-ն հասցեի ընտանիքի հիման վրա ընտրում է սկզբնական MTU-ն և խորհրդանշի ամենագույնը. IPv4-ը սկսում է 1340 բայթից, ամենագույնը՝ 1472, IPv6-ը՝ 1200 բայթից, ամենագույնը՝ 1452, մեծ շրջանակի խորհրդանշումը կարող է հասնել 8972-ի։ `MAY_FRAGMENT`-ի դեպքում բարձրացման խորհրդանշումը բաց է թողնվում։ Եթե անխտիր փոխպատասխանը աջակցվում է, `on_path_emsgsize`-ը զրոյական RTT-ով նեղացնում է վերին սահմանը, ապա տեղային և շուտ կանգի քայլերով բարձրացնում է։ Փոքր փաթեթներն սովորական, բայց մեծ փաթեթները հաճախ անհայտանալիս, որոշվում է ևղերգ, նվազեցվում մինչև 1200, ապա 3, 8, 15, 30 վայրկյանի հետ ընդհանրում է։

- `add_path_at`-ը նոր գծով տեղում ստանում է վերացված տեղը, պահպանելով գծի փաթեթների համարների վիճակը։
- `retire_path` / `retire_stale_path`-ը վերացնում են նշված կամ երկարատև պատասխան չստացած պաթ, `free_path_slot_cnt`-ը խնդրում է ազատելի տեղերի թիվը։
- `rebind_path`-ը հասցեի փոփոխության հետ վերընդատում է հակառակ կողմին, `find_rebind_path`-ը գտնում է վերընդատելի պաթ։
- `on_path_lost`-ը նշում է պաթի կորուստ, `drain_path`-ը փաթեթների դատարկելուց հետևյալն արտագոչում է։
- `register_peer_addr` / `is_known_peer`-ը կառավարում են ընդունելի հակառակ կողմի հասցեները, `observed_addr` / `announce_observed_addr`-ը մշակում են NAT-ի դիտարկված հասցեն։

### Հոսք, կաշալի և դատագրամներ

`StreamClass`-ը բաժանվում է `Control` (հաղորդագրություն և հատակագիծ), `Highspeed` (մուտքի զանգվածային) և `Smooth` (հետին և ցածր հապաղման)։ Ընկերացման հերթականությունը `Control > Highspeed > Smooth` է, `Smooth`-ը պահպանում է սնանկության զրոյական սահմանը։ `set_congestion_mode(mode, now)`-ը բոլոր ավտար չհասնող պաթերի համար փոխում է `mpath-cc`-ի ռեժիմը։

`PathState`-ը լինում է `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live`-ը որոշում է, արդյոք երթևեկությունը դեռ կարող է տարվել։ `CloseReason`-ը տարբերակում է սովորական արտագոչում, ժամանակաչափ, զբաղված, արշավման սխալ, զրկում, տարբերակի ոչ համընկնում և սեսիայի ոչ համընկնում և այլն։

### Դիտարկում

`stats()`-ը վերադարձնում է `SessionStats`, որը պարունակում է վիճակ, սեսիայի համար, պաթերի թիվ, ակտիվ պաթերի թիվ, շրջանակ և աշխատող բայթեր, առաքման արագություն և pacing արագություն, ամենափոքր `srtt`, ամենամեծ ցուցակի հապաղում, ամենատկված կորուստ, վերապտված փաթեթների թիվ, ընդունման բուֆեր և ուղարձման շարժ։

`path_stat_into(&mut Vec<PathStat>)`-ը լիցվում է պաթ առաջ ակնարկ, դաշտերը ներառում են `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`։ `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte`-ը իմաստավորում են անհատական խնդրումներ։

### Ճիգի կարգավորում և FEC

`wire` մոդուլը արտագոչում է 11 բայթանոց փաթեթի գլուխ, համատեղվող ֆրեյմ, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` և `PacketKind` տիպեր. կարող է առանց սեսիայի կառուցել կամ ստուգել փաթեթներ։

`fec` մոդուլը արտագոչում է `FecEncoder`, `FecDecoder` և `FecParityFrame`, առանց սեսիայի առաջարկելով խմբային առաջընթացային սխալի շտկում. `MpConfig`-ի `fec_group_len` և `fec_parity_cnt`-ը կառավարում են սեսիայի ներսում չնշված չափորոշիչը։

### Կարգավորում

| Դաշտ                               | Նշանակային արժեք | Իմաստ                                 |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472      | Սկզբնական և ամենագույն MTU            |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB   | Սեսիայի շրջանակ                       |
| `path_max`                         | 32               | Պաթերի ամենագույնը                    |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16        | Հապաղում և նվազեցված հաստատում        |
| `keepalive` / `idle_timeout`       | 15 s / 60 s      | Կյանքի պահպանում և դադարի ժամանակաչափ |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0            | FEC խմբերի և ստուգման փաթեթների թիվ   |
| `cc`                               | Նշանակային       | Պաթի կաշալի վերահսկման կարգավորում    |

## Գործնական չափման մանրամասներ

${ ./bench/detail.md }
