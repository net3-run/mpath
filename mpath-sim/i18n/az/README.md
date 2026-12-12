# Deterministik şəbəkə və NAT emulyatoru

`mpath-sim` çoxyollu protokolların yalnız yaddaş daxilində işləməsinə imkan verir: virtual saat diskret hadisələri irəli aparır, 9 vəziyyətli NAT şlyuzi maplamaları və filtrləməni müəyyən edir, kanal isə konfiqurasiyaya uyğun gecikmə, paket itkisi və sürət məhdudiyyəti tətbiq edir; eyni kod dəqiqələrlik WAN ssenarisini millisekundlar ərzində işlədəndə nəticə təkrarlana bilər。

O, real şəbəkə kartına bağlanmır və asinxron çalışma mühitinə də arxalanmır; `SimWorld` vasitəsilə düyünləri, soketləri, kanalları və delik açma hostunu üzə çıxararaq vahid test və regresiya hallarının birbaşa idarə edilməsinə imkan verir。

## İstifadə və interfeyslər

```rust
//! Deterministik virtual şəbəkədə əl sıxışmasının başa çatdırılması və bir axının ötürülməsi nümunəsi。

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Sabit seed paket itkisini, cırpıntıları və zamanlamanı tamamilə təkrarlana bilən edir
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

  // Virtual soketi bağlayın və serverin ictimai ünvanını əldə edin
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Hər dəfə virtual zamanı 2 ms irəli aparın, ta ki, hər iki tərəf əl sıxışmasını başa çatdırsın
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

  // Bir axın göndərin, qarşı tərəfdən oxuyun və sonda FIN ilə bitirin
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
  println!("Virtual zaman {:?} {} bayt alındı", world.elapsed(), got.len());
  Ok(())
}
```

Tam kod [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) ünvanında mövcuddur。

### `SimWorld`

`SimWorld::new(seed)` klonlaşdırıla bilən dünya tutucusu yaradır; eyni seed və əməliyyat ardıcıllığı eyni nəticəni verir。

- `add_node` / `add_node_with_nat`：düyün və onun NAT davranışını əlavə edir, düyün ID-sini qaytarır。
- `bind_socket` / `bind_socket_with_mtu`：düyündə virtual UDP və ya TCP soketini bağlayır。
- `node_pub_addr`：düyünün NAT maplamasından sonra əldə etdiyi ictimai ünvanı götürür。
- `set_node_profile` / `set_socket_profile`：kanal parametrlərini əvəz edir。
- `set_blackout` / `set_socket_blackout`：kanal kəsilməsini simulyasiya edir。
- `rebind_nat`：düyünün ictimai IP-sini dəyişdirərək gəzinti ssenarisini əhatə edir。
- `node_stat`：yığılmış göndərilən/alınan, paket itkisi və ECN sayını oxuyur。
- `now` / `elapsed` / `advance_by` / `step`：virtual zamanı irəli aparır。
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`：paket tutma və paket başlıqlarının ardıcıllıq izləməsi。

### `LinkProfile`

Birtərəfli kanalın fiziki və operator xüsusiyyətlərini təsvir edir; standart dəyər 20 ms-lik təmiz kanaldır：

- `prop_delay`, `jitter`：yayılma gecikməsi və bərabər cırpıntı。
- `bw_bps`, `queue_byte_cap`：DropTail məhdudlaşdırıcı zolaq eni və növbənin yuxarı həddi。
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`：bir və ya iki sürətli jeton çəlləyi; paket atmaq və ya ECN işarələmək mümkündür。
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`：müstəqil paket itkisi və Gilbert-Elliott partlayışlı paket itkisi。
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`：qeyri-sıralanma və ağır quyruqlu gecikmə pikləri。
- `ack_compress_span`：kiçik ACK-ları birləşdirir。
- `blackout`, `block_udp`, `mtu`：kanal kəsimi, yalnız UDP-nin bloklanması və yol MTU qara dəliyi。
- `codel_target`, `codel_interval`, `codel_ecn`：CoDel aktiv növbə idarəetməsi。
- `tcp_rto`：etibarlı TCP daşıyıcısında paket itirildikdən sonra yenidən göndərmə gözləmə müddəti。

`SimLinkStat` hər istiqamət üzrə göndərilən/alınan bayt/paket sayını, həmçinin təsadüfi, növbə, jeton çəlləyi, NAT, MTU, CoDel və qara dəlik səbəbləri ilə paket itkisi, ECN işarələri və TCP yenidən göndərmə sayını ümumiləşdirir。

### `SimNat`

`SimNat` `NatType` üzrə marşrutlaşdıran real vəziyyət şlyuzidir：konusvari NAT üçün ucu müstəqil maplamaları saxlayır, simmetrik NAT üçün isə məqsəd tuple-una görə port ayırır və müvafiq olaraq ucu müstəqil, ünvan asılı və port asılı daxilolma filtrlərini həyata keçirir。`with_port_range` maplama port fəzasını daraldıb və ya genişləndirməyə imkan verir; bu, sərt simmetrik ssenarilərin yaradılması üçün istifadə olunur。

### Sessiyaların idarə edilməsi

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`：bir cüt sessiyanın göndərmə-alma prosesini və zamanlayıcılarını irəli aparır。
- `drive_flow_li(world, flow_li, step)`：eyni məhdudlaşdırıcı düyünü paylaşan bir neçə `SimFlow` qrupunu eyni vaxtda irəli aparır。
- `run_pair(world, future_a, future_b, max_sim_dur)`：virtual zaman üzrə iki future-i paralel sorğulayır; delik açma kimi asinxron proseslər üçün uyğundur。

### Delik açma və relays

`world.host(node_id)` `SimPunchHost` qaytarır və `mpath_punch::PunchHost` interfeysini həyata keçirir; bu, real delik açma strategiyalarının simulyasiya düyünlərində işləməsinə imkan verir。`SimControlPair::new(world, ep_a, ep_b, one_way)` yayılma gecikməsi olan bir cüt idarəetmə kanalı yaradır və eyni zamanda `ControlChannel` ilə `PunchSignal` interfeyslərini həyata keçirir。

`RelayLink::new(inner, relay_addr, peer_addr, channel)` istənilən kanala 4 baytlıq `ChannelData` başlığı əlavə edir və kanala görə relays trafiki çoxaltdır; `RelayQueue::push_drop_oldest` və `PushOutcome` məhdud növbə ilə atma strategiyası təmin edir, `ChannelDataHdr` isə başlıqların kodlaşdırma və açılmasından cavabdehdir。

### Paket tutma və izləmə

`PcapWriter` libpcap formatında fayl yazaraq Wireshark vasitəsilə yoxlamağa imkan verir; `SimPacketTrace` göndərilmiş hər bir mesajın düyününü, paket növünü, nömrəsini və uzunluğunu qeydə alaraq yoxlama xərcləri və FEC nisbətinin təsdiqlənməsini təmin edir。

### Əlaqəli crate-lar

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Sınaqdan keçirilən sans-I/O sessiyası.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Keçid və bufer abstraksiyaları.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT növü tərifləri.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Simulyasiya hostunda delik açma strategiyasının icrası.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Eyni sessiyanın real icra mühitində həyata keçirilməsi.
