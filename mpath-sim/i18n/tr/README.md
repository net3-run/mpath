# Deterministik Ağ ve NAT Simülatörü

`mpath-sim`, çok yollu protokollerin yalnızca bellek içinde çalışmasını sağlar: sanal saat ayrık olayları ilerletir, 9 durumlu NAT ağ geçidi eşleştirmeleri ve filtrelemeleri belirler, bağlantılar yapılandırmaya göre gecikme, paket kaybı ve hız sınırlaması uygular; aynı kod dakikalar süren bir WAN senaryosunu milisaniyeler içinde çalıştırabilir ve sonuçlar tekrarlanabilir.

Gerçek ağ arayüzlerine bağlı değildir, asenkron çalışma zamanına da güvenmez; `SimWorld` aracılığıyla düğümleri, soketleri, bağlantıları ve delme ana bilgisayarını birim testleri ile geri dönüştürme test vakalarının doğrudan yönlendirmesi için sunar.

## Kullanım ve Arayüz

```rust
//! Deterministik sanal ağda el sıkışmayı tamamlayıp bir akışın aktarılmasını gösterir.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Sabit tohum, paket kaybı, sarsıntı ve zamanlamanın tamamen tekrarlanabilir olmasını sağlar.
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

  // Sanal soketi bağlar ve sunucunun genel IP adresini alır.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Her adımda 2 ms sanal zaman ilerletir, her iki taraf da el sıkışmayı tamamlayana kadar devam eder.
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

  // Bir akış gönderir, karşı tarafta okur ve son olarak FIN ile sonlandırır.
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
  println!("Sanal zaman {:?} {} bayt alındı", world.elapsed(), got.len());
  Ok(())
}
```

Tam kod için [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) adresine bakın.

### `SimWorld`

`SimWorld::new(seed)` klonlanabilir bir dünya tutamacı oluşturur; aynı tohum ve işlem dizisi aynı sonucu verir.

- `add_node` / `add_node_with_nat`: bir düğüm ve NAT davranışı ekler, düğüm kimliğini döndürür.
- `bind_socket` / `bind_socket_with_mtu`: düğümde sanal bir UDP veya TCP soketi bağlar.
- `node_pub_addr`: düğümün NAT eşlemesinden sonraki genel IP adresini alır.
- `set_node_profile` / `set_socket_profile`: bağlantı parametrelerini değiştirir.
- `set_blackout` / `set_socket_blackout`: bağlantı kesintisini simüle eder.
- `rebind_nat`: düğümün genel IP adresini değiştirmesini sağlar, bu da gezgin senaryoları kapsar.
- `node_stat`: kümülatif gönderme/alma, paket kaybı ve ECN sayımlarını okur.
- `now` / `elapsed` / `advance_by` / `step`: sanal zamanı ilerletir.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: paket yakalama ve paket başı izleme.

### `LinkProfile`

Bir yönlü bağlantının fiziksel ve operatör özelliklerini tanımlar; varsayılan değer 20 ms'lik temiz bir bağlantıdır:

- `prop_delay`, `jitter`: yayılma gecikmesi ve tekdüze sarsıntı.
- `bw_bps`, `queue_byte_cap`: DropTail darboğaz bant genişliği ve kuyruk üst sınırı.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: tek veya çift hızlı jeton kovası; paket kaybetme veya ECN işaretleme yapabilir.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: bağımsız paket kaybı ve Gilbert-Elliott aniden artan paket kaybı.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: sıralama bozukluğu ve ağır kuyruklu gecikme zirveleri.
- `ack_compress_span`: küçük ACK'ları birleştirir.
- `blackout`, `block_udp`, `mtu`: bağlantı kesintisi, yalnızca UDP engelleme, yol MTU kara deliği.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel aktif kuyruk yönetimi.
- `tcp_rto`: güvenilir TCP taşıyıcısında segment kaybı sonrası yeniden iletim bekleme süresi.

`SimLinkStat`, her yönde gönderilen/alınan bayt/paket sayısını, ayrıca rastgele, kuyruk, jeton kovası, NAT, MTU, CoDel, kara delik gibi paket kaybı nedenlerini, ECN işaretlerini ve TCP yeniden iletim sayımlarını toplar.

### `SimNat`

`SimNat`, `NatType`'e göre yönlendirme yapan gerçek bir durum ağ geçididir: konik NAT için uç noktadan bağımsız eşleştirmeleri sürdürür, simetrik NAT için hedef kümesine göre port atar ve sırasıyla uç noktadan bağımsız, adrese bağlı ve porta bağlı gelen filtrelemeleri uygular. `with_port_range`, eşleme port aralığını daraltabilir veya genişletebilir; bu, katı simetrik senaryolar oluşturmak için kullanılır.

### Oturum Yönlendirme

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: bir oturum çiftinin gönderme/alma ve zamanlayıcılarını ilerletir.
- `drive_flow_li(world, flow_li, step)`: aynı darboğaz düğümünü paylaşan birden fazla `SimFlow` grubunu aynı anda ilerletir.
- `run_pair(world, future_a, future_b, max_sim_dur)`: sanal zaman üzerinde iki future'ı eş zamanlı olarak sorgular; delme gibi asenkron süreçler için uygundur.

### Delme ve Aktarma

`world.host(node_id)`, `SimPunchHost` döndürür; bu, `mpath_punch::PunchHost` arayüzünü uygular ve gerçek delme stratejilerinin simüle edilen düğümlerde çalışmasını sağlar. `SimControlPair::new(world, ep_a, ep_b, one_way)`, yayılma gecikmesi olan bir kontrol kanalı çifti oluşturur ve aynı zamanda `ControlChannel` ile `PunchSignal` arayüzlerini uygular.

`RelayLink::new(inner, relay_addr, peer_addr, channel)`, herhangi bir bağlantıya 4 baytlık bir `ChannelData` başlığı ekler ve kanala göre aktarma trafiğini çoğullar; `RelayQueue::push_drop_oldest` ve `PushOutcome`, sınırlı kuyruk ve atma politikası sunar; `ChannelDataHdr` ise başlık kodlama ve kod çözme işlemlerini yönetir.

### Paket Yakalama ve İzleme

`PcapWriter`, libpcap formatında yazarak Wireshark ile inceleme yapmayı kolaylaştırır; `SimPacketTrace`, gönderilen her mesajın düğümünü, paket türünü, sıra numarasını ve uzunluğunu kaydeder; bu, doğrulama maliyetleri ve FEC oranı için kullanılır.

### İlgili Crate'ler

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Test edilen sans-I/O oturumu.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Bağlantı ve arabellek soyutlamaları.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT türü tanımları.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Simüle edilen ana makinede delme stratejisi çalıştırma.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Aynı oturumun gerçek çalışma zamanındaki uygulaması.
