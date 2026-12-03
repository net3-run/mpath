# Köp mənalı etibarlı ötürmə protokolu

`MpSession` I/O-suz köp mənalı etibarlı ötürmə vəziyyət maşınıdır: çağırıcı alınan datagramları və `Instant` qiymətini daxil edir, gözləyən datagramları çıxarır. Handshake, hər yol üçün müstəqil pakət nömrəsi fəzası, yol arası seçili təkrar ötürmə, axın cədvəli və tıjac nəzarəti bütün vəziyyət maşını daxilində tamamlanır.

Eyni sessiya axına görə `Control` / `Highspeed` / `Smooth` göndəriş kanalını seçə bilər; hər yol sürətli və hamar iki tıjac nəzarəti kanalını saxlayır; yol əlavə edilə, sərvisdən çıxarıla, yerində devralına və yenidən bağlana bilər — çoxlu NIC, gezmə və avarya keçidi üçün nəzərdə tutulub.

Əsas hissə async runtime-dan asılı deyil. Siqnal formatı [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-dən, tıjac alqoritmi [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc)-dən yenidən istifadə olunur; async sürət haqqında [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) və [hio](https://atomgit.com/net3/hio)-ya baxın.

## Performans

${ ./bench/overview.md }

## İstifadə və interface

```rust
//! Yaddaş daxili loopback növbəsində iki runtime-suz `MpSession` qarşı tərəfi qurmaq və məlumat mübadiləsi aparmaq nümunəsi.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Bu turda gözləyən datagramları çıxar, paket-paket qarşı tərəfə təhvil ver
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

  // Server tərəfi yerli portu əvvəlcədən qoyur, müştəri aktiv şəkildə server yolunu əlavə edir
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Gətirlə handshake aparmaq, iki tərəf Active vəziyyətinə keçincəyə qədər
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Sürətli ardıcıllıq axınını aç, yaz və bitir
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Qarşı tərəfin bərpasını sür, tam bloku çıxar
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

`new(role, cfg, local_port_li, now)` sessiya yaradır; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` bağlantı vəziyyətini sorğulayır.

Məlumat girişi `on_datagram(path_id, &[u8], now)` və sıfır kopya `on_datagram_bytes(path_id, Bytes, now)`-dır; qaytarış dəyəri sərf olunan bayt sayıdır. Məlumat çıxışı `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`-dir, və ya `TxSink`-in `poll_transmit_into` ilə çağırıcı bufer hovuzuna yerində yazır. `next_timer(now)` növbəki sürmə vaxtını qaytarır.

Axın interface: `open_stream(class, ordered)` axın yaradır, `queue_send` / `queue_send_or_return` yazır, `finish_stream` göndərməni bitirir, `poll_chunk` `Chunk { stream, data, fin }` bloğunu çıxarır, `set_stream_class` aktiv axını yerində kanal dəyişdirməyə imkan verir.

Sessiya səviyyəli etibarsız datagramlar `max_datagram_payload`, `queue_datagram` və `poll_datagram` ilə emal olunur.

### Yol idarəetməsi

`add_path` / `add_path_with_caps` / `add_path_with_meta` yol əlavə edir və yol nömrəsini qaytarır. `add_path_with_meta` ünvan ailəsinə görə başlanğıc MTU və araşdırma üst səviyyəsini seçir: IPv4 1340 baytdan başlayır, üst səviyyə 1472; IPv6 1200 baytdan başlayır, üst səviyyə 1452; qrammaç çərçivə göstərişi 8972-ə çata bilər. `MAY_FRAGMENT` ilə yuxarı araşdırma atlanır; bölünmə dəstəklənirsə, `on_path_emsgsize` üst səviyyəni sıfır RTT ilə daraldır, sonra yerə və erkən dayanma addımı ilə yuxarı araşdırır. Kiçik paketlər normal gedib böyük paketlər ardıcıl itirsə, qara delik müəyyən edilir; 1200-ə endirilənqan 3, 8, 15, 30 saniyə geri çəkilmə ilə yenidən araşdırılır.

- `add_path_at` yeni kanalla sərvisdən çıxarılmış yeri yerində devralır, xətt pakət nömrəsi vəziyyətini qoruyur.
- `retire_path` / `retire_stale_path` göstərilmiş və ya uzun müddət cavabsız olan yolu sərvisdən çıxarır; `free_path_slot_cnt` geri qaytarıla bilən yeri sorğulayır.
- `rebind_path` ünvan dəyişməsindən sonra qarşı tərəfi yenidən bağlayır; `find_rebind_path` yenidən bağlana bilən yolu tapır.
- `on_path_lost` yolun itdiyini qeyd edir; `drain_path` getməkdə olan paketləri boşaltanqan bağlayır.
- `register_peer_addr` / `is_known_peer` qəbul oluna bilən qarşı tərəf ünvanlarını saxlayır; `observed_addr` / `announce_observed_addr` NAT müşahidə ünvanlarını emal edir.

### Axın, tıjac və datagramlar

`StreamClass` `Control` (siqnal və kataloq), `Highspeed` (qabaq sahə kütləvi) və `Smooth` (fon və aşağı gecikmə) olub; cədvəl ardıcıllığı `Control > Highspeed > Smooth`-dur, `Smooth` aclıqdan qoruma alt həddini saxlayır. `set_congestion_mode(mode, now)` bütün etibarsız yolların `mpath-cc` rejimini dəyişdirir.

`PathState` `Probe`, `Active`, `Standby`, `Draining`, `Closed` olub; `is_live` axını daşıya biləcəyini yoxlayır. `CloseReason` normal bağlanma, zaman çəkir, məşğul, protokol xətası, rədd, versiya uyğunsuzluğu və sessiya uyğunsuzluğunu fərqləndirir.

### Müşahidə

`stats()` `SessionStats` qaytarır; vəziyyət, sessiya nömrəsi, yol sayı, aktiv yol sayı, pəncərə və getməkdə olan baytlar, çatdırma sürəti və pacing sürəti, minimum `srtt`, maksimum növbə gecikməsi, pis itirmə faizi, təkrar paket sayı, qəbul buferi və göndəriş növbəsi daxildir.

`path_stat_into(&mut Vec<PathStat>)` yol üzrə anlıq snapşotları doldurur; sahələr `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` daxildir. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` tək element sorğusu təmin edir.

### Siqnal formatı və FEC

`wire` modulu 11 bayt pakət başlığı, birləşdirilə bilən çərçivələr, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` və `PacketKind` tiplərini eksport edir; sessiyadan ayrı paket qurmaq və ya yoxlamaq üçün istifadə oluna bilər.

`fec` modulu `FecEncoder`, `FecDecoder` və `FecParityFrame`-i eksport edir; sessiyadan kənarda qruplu qabağa doğru xatə düzəlişi təmin edir; `MpConfig`-ın `fec_group_len` və `fec_parity_cnt` sessiya daxilindəki standart nisbəti idarə edir.

### Konfiqurasiya

| Sahə                               | Standart qiymət | Məna                                      |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472     | Başlanğıc və üst MTU                      |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB  | Sessiya pəncərəsi                         |
| `path_max`                         | 32              | Yol üst səviyyəsi                         |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16       | Gecikmə və endirimli təsdiq               |
| `keepalive` / `idle_timeout`       | 15 s / 60 s     | Sağlam saxlama və boşda qalma zaman çəkir |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0           | FEC qrup və yoxlama paket sayı            |
| `cc`                               | Standart        | Yol tıjac nəzarəti konfiqurasiyası        |

## Performans qiymətləndirməsi təfərrüatları

${ ./bench/detail.md }
