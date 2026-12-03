# Ko'p kanal ishonchli uzatish protokoli

`MpSession` – kirish/chiqish operatsiyasisiz ko'p kanal ishonchli uzatish holat makinasidir: chaqiruvchi kelgan datagramma va `Instant` ni tizimga kiritadi, yuborilishi kutilayotgan datagrammalarni esa chiqarib oladi. Qo'l silkitish, har bir kanal uchun mustaqil paket raqami maydoni, kanallar orasida tanlovli qayta uzatish, oqim jadvali va tugini nazorati – barchasi holat makinasida bajariladi.

Bir xil sessiyada oqim asosida `Control` / `Highspeed` / `Smooth` yuborish kanallarini tanlash mumkin; har bir kanalda yuqori tezlik va silliq tugini nazorati kanallari saqlanadi; kanallarni qo'shish, bekor qilish, joyida olib kelish va qayta bog'lash mumkin – bu ko'p tarmoq adapteri, tarmoq sayohati va nosozlik almashtirish rejimlarida qo'llaniladi.

Yadro asinxron runtime'ga bog'liq emas. Chiziq formati [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) dan, tugini algoritmi [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) dan foydalaniladi; asinxron haydovchi [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) va [hio](https://atomgit.com/net3/hio) da ko'rsatilgan.

## Ilova

${ ./bench/overview.md }

## Foydalanish va interfeys

```rust
//! Xotiradagi loopback navbatida ikkita runtime'siz `MpSession` tomonlarni o'rnatish va ular orasida ma'lumot almashishni namoyish etadi.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Joriy qadamda yuborilishi kutilayotgan datagrammalarni chiqarib olish va ularni pakettan-paket qarshi tomonga uzatish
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

  // Server tomon mahalliy portni oldindan sozlaydi, mijoz tomoni esa server tomon kanalini faol qo'shadi
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Ikkala tomon `Active` holatga kirgunicha qo'l silkitishni qayta-qayta takrorlash
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Yuqori tezlikli tartiblangan oqimni ochish, yozish va yakunlash
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Qarshi tomondagi qayta tiklashni boshqarish, butun bo'lakni chiqarib olish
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

`new(role, cfg, local_port_li, now)` sessiyani yaratadi; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` – ulanish holatini so'rov qilish.

Ma'lumot kirish nuqtasi – `on_datagram(path_id, &[u8], now)` va nol nusxalashli `on_datagram_bytes(path_id, Bytes, now)`, qaytariladigan qiymat – sarflangan baytlar soni. Ma'lumot chiqish nuqtasi – `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, yoki `TxSink` ning `poll_transmit_into` orqali chaqiruvchi bfer havuziga joyida yozish. `next_timer(now)` keyingi boshqarish nuqtasini qaytaradi.

Oqim interfeysi: `open_stream(class, ordered)` oqimni yaratadi, `queue_send` / `queue_send_or_return` yozadi, `finish_stream` yuborishni yakunlaydi, `poll_chunk` `Chunk { stream, data, fin }` ni chiqarib oladi, `set_stream_class` faol oqim kanalini joyida almashtiradi.

Sessiya darajasidagi ishonchsiz datagrammalar `max_datagram_payload`, `queue_datagram` va `poll_datagram` orqali boshqariladi.

### Kanal boshqaruvi

`add_path` / `add_path_with_caps` / `add_path_with_meta` kanallarni qo'shadi va kanal raqamini qaytaradi. `add_path_with_meta` manzil oilasi asosida boshlang'ich MTU va tekshiruv chegarasini tanlaydi: IPv4 1340 baytdan boshlanadi, chek 1472; IPv6 1200 baytdan boshlanadi, chek 1452; jumbo paket eslatmasi 8972 gacha bo'lishi mumkin. `MAY_FRAGMENT` bo'lsa yuqoriga tekshirish o'tkazib yuboriladi; bo'linmaslik qo'llab-quvvatlansa, `on_path_emsgsize` orqali nol RTT da yuqori chegara toraytiriladi, so'ng plato va erta to'xtatish qadami bo'yicha yuqoriga tekshiriladi. Kichik paketlar normal, lekin katta paketlar uzluksiz yo'qolinganda qora deya aniqlanadi, 1200 ga tushirilgach 3, 8, 15, 30 soniyali kechikish bilan qayta tekshiriladi.

- `add_path_at` yangi kanal orqali bekor qilingan slotni joyida olib keladi va kanal paket raqami holatini saqlab qoladi.
- `retire_path` / `retire_stale_path` belgilangan yoki uzoq vaqt javobsiz kanalni bekor qiladi, `free_path_slot_cnt` qayta ishlatiladigan slotlarni so'rov qiladi.
- `rebind_path` manzil o'zgarishidan so'ng qarshi tomonga qayta bog'laydi, `find_rebind_path` qayta bog'lash mumkin bo'lgan kanallarni topadi.
- `on_path_lost` kanal yo'qolganini belgilaydi, `drain_path` yo'lda turgan paketlarni bo'shatgach yopadi.
- `register_peer_addr` / `is_known_peer` qabul qilinadigan qarshi tomon manzillarini saqlab turadi, `observed_addr` / `announce_observed_addr` NAT kuzatilgan manzillarni boshqaradi.

### Oqim, tugini va datagrammalar

`StreamClass` `Control` (signal va katalog), `Highspeed` (oldinga chiqqan partiya) va `Smooth` (orqa fon va past kechikish) bo'limlariga bo'linadi; jadval tartibi `Control > Highspeed > Smooth`, `Smooth` ochlikdan himoya cheklovi saqlanadi. `set_congestion_mode(mode, now)` barcha ishonchsiz kanallar uchun `mpath-cc` rejimini almashtiradi.

`PathState` `Probe`, `Active`, `Standby`, `Draining`, `Closed` holatlari; `is_live` trafikni hali ham tashishi mumkinligini aniqlaydi. `CloseReason` normal yopish, muddat o'tishi, bandlik, protokol xatosi, rad etish, versiya mosligi yo'qligi va sessiya mosligi yo'qligini farqlaydi.

### Kuzatish

`stats()` `SessionStats` ni qaytaradi: holat, sessiya raqami, kanallar soni, faol kanallar soni, oyna va yo'lda bo'lgan baytlar, yetkazish va pacing tezligi, minimal `srtt`, maksimal navbat kechikishi, eng yomon paket yo'qotish darajasi, qayta uzatilgan paketlar soni, qabul bferi va yuborish navbati.

`path_stat_into(&mut Vec<PathStat>)` kanal-kanal snapshot'ini to'ldiradi, maydonlar `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` ni o'z ichiga oladi. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` alohida so'rov uchun xizmat qiladi.

### Chiziq formati va FEC

`wire` moduli 11 baytli paket sarlavhasi, birlashtiriladigan fremlar, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` va `PacketKind` kabi turlarni eksport qiladi; sessiyadan mustaqil paket tuzish yoki tekshirish mumkin.

`fec` moduli `FecEncoder`, `FecDecoder` va `FecParityFrame` ni eksport qiladi, sessiya tashqarisida guruhli oldinga tuzatishni ta'minlaydi; `MpConfig` ning `fec_group_len` va `fec_parity_cnt` sessiya ichidagi standart nisbatni boshqaradi.

### Sozlamalar

| Maydon                             | Standart qiymat | Ma'nosi                                |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472     | Boshlang'ich va chek MTU               |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB  | Sessiya oynasi                         |
| `path_max`                         | 32              | Kanallar yuqori chegarasi              |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16       | Kechiktirilgan va kam sonli tasdiqlash |
| `keepalive` / `idle_timeout`       | 15 s / 60 s     | Jonli saqlash va bo'sh turish muddati  |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0           | FEC guruh va tekshiruv paketlari soni  |
| `cc`                               | Standart        | Kanal tugini nazorati sozlamalari      |

## Ilova baholash tafsilotlari

${ ./bench/detail.md }
