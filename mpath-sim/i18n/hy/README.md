# Վերապահողական ցանցի և NAT-ի սիմուլյատոր

`mpath-sim`-ը բազմուղի արձանագրությունները գործարկում է զուտ հիշողության մեջ․ վիրտուալ ժամացույցը առաջ է մղում դիսկրետ իրադարձությունները, 9 վիճակով NAT-շրջանային դարպասը որոշում է համապատասխանեցումներն ու զտումը, իսկ կապերը կարգավորումների համաձայն կիրառում են ուշացում, փաթեթների կորուստ և արագության սահմանափակում։ Միևնույն կոդով րոպեների տևողությամբ WAN-սցենարները կարող են ավարտվել միլիվայրկյունների ընթացքում՝ ապահովելով կրկնելի արդյունքներ։

Այն չի կապվում իրական ցանցային քարտերի հետ և կախված չէ ասինխրոն ռունտայմից։ `SimWorld`-ի միջոցով այն բացում է հանգույցները, socket-ները, կապերը և ծակահարման հյուրընկալողները՝ միավորային ու ռեգրեսիոն թեստերի ուղղակի կառավարման համար։

## Օգտագործում և ինտերֆեյսներ

```rust
//! Ցուցադրում է հաստատման ձևակերպումը և մեկ հոսքի փոխանցումը վերապահողական վիրտուալ ցանցում։

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Հաստատուն սերմը թույլ է տալիս լիովին կրկնել փաթեթների կորուստը, թրթռումը և ժամանակագրումը։
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Կապում ենք վիրտուալ socket-ը և ստանում սերվերի հանրային հասցեն։
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Վիրտուալ ժամանակն առաջ ենք մղում 2 ms-ով յուրաքանչյուր անգամ՝ մինչև երկու կողմերն էլ ավարտեն հաստատումը։
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Ուղարկում ենք մեկ հոսք և կարդում հակառակ կողմում, ապա ավարտում FIN-ով։
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Վիրտուալ ժամանակ՝ {:?}, ստացվեց {} բայթ", world.elapsed(), got.len());
  Ok(())
}
```

Ամբողջական կոդը տեղադրված է [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)։

### `SimWorld`

`SimWorld::new(seed)`-ը ստեղծում է կլոնավորելի աշխարհի հանդես․ նույն սերմն ու գործողությունների հաջորդականությունը տալիս են նույն արդյունքը։

- `add_node` / `add_node_with_nat`․ ավելացնում է հանգույց և NAT-ի վարքագիճ՝ վերադարձնելով հանգույցի ID-ն։
- `bind_socket` / `bind_socket_with_mtu`․ հանգույցում կապում է վիրտուալ UDP կամ TCP socket։
- `node_pub_addr`․ վերադարձնում է հանգույցի՝ NAT-ի համապատասխանեցումից հետո ստացած հանրային հասցեն։
- `set_node_profile` / `set_socket_profile`․ փոխարինում է կապի պարամետրերը։
- `set_blackout` / `set_socket_blackout`․ մոդելավորում է կապի ընդհատումը։
- `rebind_nat`․ հանգույցին ստիպում է փոխել հանրային IP-ն՝ ռոումինգի սցենարներ մոդելավորելու համար։
- `node_stat`․ կարդում է կուտակված ուղարկված-ստացված տվյալների, փաթեթների կորստի և ECN-ի հաշվարկները։
- `now` / `elapsed` / `advance_by` / `step`․ առաջ են մղում վիրտուալ ժամանակը։
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`․ փաթեթների քաշում և յուրաքանչյուր փաթեթի գլխավոր հատվածի հետագիծ։

### `LinkProfile`

Նկարագրում է միակողմանի կապի ֆիզիկական և օպերատորային բնութագրերը․ լռելյայն արժեքը 20 ms տևողությամբ մաքուր կապ է․

- `prop_delay`, `jitter`․ տարածման ուշացում և հավասարաչափ թրթռում։
- `bw_bps`, `queue_byte_cap`․ DropTail-ի սահմանափակող թողունակությունը և հերթի առավելագույն ծավալը։
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`․ մեկ կամ երկու արագությամբ թոքենային դույլ, որը կարող է կորցնել փաթեթներ կամ նշել ECN։
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`․ անկախ փաթեթների կորուստ և Gilbert-Elliott-ի պայթյունային կորուստ։
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`․ անկարգավորվածություն և ծանր պոչով ուշացման գագաթնակետեր։
- `ack_compress_span`․ միավորում է փոքր ACK-ները։
- `blackout`, `block_udp`, `mtu`․ կապի ընդհատում, միայն UDP-ի արգելափակում և ճանապարհային MTU-ի սև խոռոչ։
- `codel_target`, `codel_interval`, `codel_ecn`․ CoDel-ի ակտիվ հերթի կառավարում։
- `tcp_rto`․ հուսալի TCP-ի կրող հատվածի կորստից հետո վերանունակման սպասման ժամանակը։

`SimLinkStat`-ը ամփոփում է յուրաքանչյուր ուղղությամբ ուղարկված-ստացված բայթերի ու փաթեթների թիվը, ինչպես նաև պատահականության, հերթի, թոքենային դույլի, NAT-ի, MTU-ի, CoDel-ի, սև խոռոչի և այլ պատճառներով փաթեթների կորուստը, ECN-ի նշումները և TCP-ի վերանունակումների թիվը։

### `SimNat`

`SimNat`-ը `NatType`-ի համաձայն ուղղորդող իրական վիճակային դարպաս է․ կոնուսային NAT-ի համար պահպանում է կողմերից անկախ համապատասխանեցումներ, իսկ համաչափ NAT-ի համար նպատակի տուպլի համար հատկացնում է պորտեր՝ համապատասխանաբար իրականացնելով կողմերից անկախ, հասցեից կախված և պորտից կախված մուտքային զտում։ `with_port_range`-ը կարող է նեղացնել կամ լայնացնել համապատասխանեցման պորտերի տիրույթը՝ խիստ համաչափ սցենարներ ստեղծելու համար։

### Սեսիոնների կառավարում

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`․ առաջ է մղում սեսիոնների զույգի ուղարկումները, ստացումները և ժամանակացույցները։
- `drive_flow_li(world, flow_li, step)`․ միաժամանակ առաջ է մղում `SimFlow`-ի մի քանի խմբեր՝ օգտագործելով նույն սահմանափակող հանգույցը։
- `run_pair(world, future_a, future_b, max_sim_dur)`․ վիրտուալ ժամանակում համատեղ հարցնում է երկու future-ներին՝ հարմար ծակահարման և այլ ասինխրոն գործընթացների համար։

### Ծակահարում և միջնորդում

`world.host(node_id)`-ը վերադարձնում է `SimPunchHost`-ը, որն իրականացնում է `mpath_punch::PunchHost`-ը՝ իրական ծակահարման ռազմավարությունները սիմուլյացված հանգույցներում գործարկելու համար։ `SimControlPair::new(world, ep_a, ep_b, one_way)`-ը ստեղծում է տարածման ուշացումով վերահսկման ալիքների զույգ՝ միաժամանակ իրականացնելով `ControlChannel`-ն ու `PunchSignal`-ը։

`RelayLink::new(inner, relay_addr, peer_addr, channel)`-ը ցանկացած կապի վրա ավելացնում է 4 բայթանոց `ChannelData` գլխավոր հատված՝ ալիքների համաձայն բազմապատկելով միջնորդվող հոսքերը․ `RelayQueue::push_drop_oldest`-ն ու `PushOutcome`-ը ապահովում են սահմանափակ հերթ և թողնելու ռազմավարություն, իսկ `ChannelDataHdr`-ը պատասխանատու է գլխավոր հատվածի կոդավորման և ապակոդավորման համար։

### Փաթեթների քաշում և հետագիծ

`PcapWriter`-ը կարող է գրել libpcap ձևաչափով՝ հեշտացնելով Wireshark-ով ստուգումը․ `SimPacketTrace`-ը գրանցում է յուրաքանչյուր ուղարկված հաղորդագրության հանգույցը, փաթեթի տեսակը, հերթական համարը և երկարությունը՝ հաստատումների ծախսն ու FEC-ի համամասնությունը ստուգելու համար։

### Առնչվող crate-ներ

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)՝ ստուգման ենթարկվող sans-I/O նստաշրջանը։
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)՝ կապի և բուֆերավորման աբստրակցիաները։
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)՝ NAT-ի տեսակների սահմանումները։
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)՝ պատրույգի ռազմավարության գործարկումը մոդելավորված հյուրընկալողի վրա։
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)՝ նույն նստաշրջանի իրականացումը իրական ժամանակի միջավայրում։
