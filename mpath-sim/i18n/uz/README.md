# Deterministik tarmoq va NAT simulatori

`mpath-sim` ko'p yo'nalishli protokollarni sof xotira muhitida ishlaydigan qiladi: virtual soat diskret hodisalarni oldinga suradi, 9 holatli NAT shlyuzi mapping va filtrlashni belgilaydi, kanallar sozlamaga muvofiq kechikish, paket yo'qotish va tezlik cheklashini qo'llaydi; bir xil kod daqiqa darajadagi WAN ssenariylarini millisekund ichida bajaradi va natijalar to'liq takrorlanadi.

U haqiqiy tarmoq interfeysiga bog'lanmaydi va asinxron runtime'ga tayanmaydi; `SimWorld` orqali tugunlar, socketlar, kanallar va NAT teshig'i ochish uchun hosting'ni ochadi, birlik testlar va regressiya testlari to'g'ridan-to'g'ri boshqarishi uchun.

## Foydalanish va interfeys

```rust
//! Deterministik virtual tarmoqda qo'lsiymanishni yakunlash va bir oqimni uzatishni namoyish qilish.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Statik seed paket yo'qotish, jitter va ketma-kesimlikni to'liq takrorlash imkonini beradi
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

  // Virtual socketni bog'lash va serverning global IP manzilini olish
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Har safar 2 ms virtual vaqtni oldinga surish, ikkala tomon qo'lsiymanishini tugatguncha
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

  // Bir oqimni yuborish va qarama-qarshi tomonda o'qish, oxirida FIN bilan tugatish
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
  println!("Virtual vaqt {:?} {} bayt o'qildi", world.elapsed(), got.len());
  Ok(())
}
```

To'liq kod [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) da o'qiladi.

### `SimWorld`

`SimWorld::new(seed)` klonlash mumkin bo'lgan dunyo sarlavhasini yaratadi; bir xil seed va amallar ketma-kesimligi bir xil natijani beradi.

- `add_node` / `add_node_with_nat`: tugun va NAT xatti-harakatini qo'shadi, tugun IDsini qaytaradi.
- `bind_socket` / `bind_socket_with_mtu`: tugunda virtual UDP yoki TCP socketni bog'laydi.
- `node_pub_addr`: tugunning NAT orqali xosil qilingan global IP manzilini olish.
- `set_node_profile` / `set_socket_profile`: kanal parametrini almashtirish.
- `set_blackout` / `set_socket_blackout`: kanal uzilishini simulyatsiya qilish.
- `rebind_nat`: tugun global IP manzilini almashtiradi, roving ssenariyalarini qamrab oladi.
- `node_stat`: jamlangan yuborish/qabul qilish, paket yo'qotish va ECN hisoblarini o'qish.
- `now` / `elapsed` / `advance_by` / `step`: virtual vaqtni oldinga surish.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: paket ushlash va paket-bosh ma'lumot izi.

### `LinkProfile`

Bir yoʻnalishli kanalning fizik va operator xususiyatlarini tavsiflaydi, standart qiymatlar 20 ms toza kanali bildiradi:

- `prop_delay`, `jitter`: tarqalish kechikishi va birjinsiy titrash.
- `bw_bps`, `queue_byte_cap`: DropTail butn nuqta kengligi va navbat cheklovi.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: bir yoki ikki tezlikdagi token qovugʻi, paket tashlash yoki ECN belgilash mumkin.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: mustaqil paket tashlash va Gilbert-Elliott portlovchi paket tashlash.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: tartibsizlik va ogʻir dumli kechikish choʻqqilari.
- `ack_compress_span`: kichik ACK larni birlashtirish.
- `blackout`, `block_udp`, `mtu`: kanal uzilishi, faqat UDP bloklanishi, yoʻl MTU qora tuxumi.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel faol navbat boshqaruvi.
- `tcp_rto`: ishonchli TCP tashiygich qism tashlagandan keyingi qayta yuborish kutish vaqti.

`SimLinkStat` har yoʻnalishda yuborilgan/qabqilingan bayt/paket sonini, shuningdek tasodifiy, navbat, token qovugʻi, NAT, MTU, CoDel, qora tuxum kabi paket tashlash sabablari, ECN belgilari va TCP qayta yuborish sanogʻini jamlab beradi.

### `SimNat`

`SimNat` `NatType` asosida yoʻnaltiriladigan haqiqiy holatli shlyuz: konus NAT uchun nuqtadan mustaqil kartalanishni saqlaydi, simmetrik NAT uchun manzil tuplesi boʻyicha port taqsimotini amalga oshiradi, hamda alohida nuqtadan mustaqil, manzil bogʻliq, port bogʻliq kirish filtratsiyasini amalga oshiradi. `with_port_range` kartalanish port fazosini toraytirish yoki kengaytirish imkonini beradi, qattiq simmetrik skenariylarni yaratish uchun.

### Sessiyalarni boshqarish

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: bir juft sessiyaning yuborish/qabqilish va taymerlarini oldinga suradi.
- `drive_flow_li(world, flow_li, step)`: bir vaqtda bir nechta `SimFlow` guruhlarini oldinga suradi, ular bir xil butn nuqta tugunini boʻlishadi.
- `run_pair(world, future_a, future_b, max_sim_dur)`: virtual vaqt asosida ikkita future ni bir vaqtda soʻrov qiladi, toʻshish kabi asinxron jarayonlar uchun mos.

### Toʻshish va reley

`world.host(node_id)` `SimPunchHost` ni qaytaradi, `mpath_punch::PunchHost` ni amalga oshiradi, bu haqiqiy toʻshish strategiyalari simulyatsiya tugunida ishlashini taʼminlaydi. `SimControlPair::new(world, ep_a, ep_b, one_way)` tarqalish kechikishiga ega boshqaruv kanali juftini yaratadi, bir vaqtda `ControlChannel` va `PunchSignal` ni amalga oshiradi.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` istalgan kanalda 4 baytli `ChannelData` sarlavhasini qoʻshadi, kanal asosida reley trafikini qayta ishlatadi; `RelayQueue::push_drop_oldest` va `PushOutcome` chegaralangan navbat va tashlash strategiyasini taqdim etadi, `ChannelDataHdr` sarlavha kodlash/dekodlashni amalga oshiradi.

### Paket ulash va izlar

`PcapWriter` libpcap formatida yozish imkonini beradi, bu Wireshark bilan tekshirishni osonlashtiradi; `SimPacketTrace` har bir yuborilgan paketning tugunini, paket turini, tartib raqamini va uzunligini yozib oladi, bu overhead va FEC nisbatini tasdiqlash uchun ishlatiladi.

### Aloqador crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：sinovdan o'tkaziladigan sans-I/O sessiya.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：kanal va buferlash abstraksiyasi.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT turi ta'rifi.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：simulyatsiya hostida punch strategiyasini ishga tushirish.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：xuddi shu sessiyaning haqiqiy runtime muhitidagi implementatsiyasi.
