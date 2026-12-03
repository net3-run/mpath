# Çift yığın delik açma ve çoklu yol önyükleme

`mpath-boot`, çoklu yol uygulamalarının bağlantı kurma sürecini bağımsız bir önyükleme katmanına ayırır: STUN yansıması, genel ağ ile kaplama ağı/iç ağ üzerinden dört kanallı eşzamanlı delik açma, UDP yarışı, TCP eşzamanlı açma ve ağ kesintisinde port değiştirerek dolaşma; [msync](https://atomgit.com/net3/mpath/tree/main/msync) ve [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) tarafından ortak kullanılır.

Alt katman olarak [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ve [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) kullanılır.

İstemci, RFC 8305 uyarınca eşzamanlı geri dönüş yapar: UDP delik açma başladıktan 200 ms sonra tüm TCP adaylarını aynı anda arar; önce başarılı olan kazanır ve UDP engellendiğinde tüm delik açma penceresini beklemeye devam etmez. Aday profili önce yerel makine arabirimlerini tarar; genel ağ veya ULA IPv6 yoksa v6 STUN'u atlar.

## Kullanım ve arayüzler

```rust
//! Paylaşılan port görünümü, çift yığın aday profili ve düz metin/karıştırılmış taşıyıcı oluşturmayı gösterir.

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // Ortak kullanılan dört hatlı UDP portlarını ve TCP dinleme portlarını toplar.
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Eşin görebildiği IP'ye göre delik açma aday profili oluşturur ve UDP/TCP adres listesini çıkarır.
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Sonraki bağlantı kurulumu için seçilecek sıfır yapılandırmalı düz metin veya karıştırılmış taşıyıcı.
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### İletim taşıyıcıları

- `PlainCarrier`: `HioLink`'in düz metin UDP/TCP iletimini doğrudan kullanır.
- `ObfsCarrier`: Her UDP/TCP alt yolu için `ObfsLink` uygular ve paylaşılan port demultiplekslemesine uyarlanır.
- `AeadCarrier`: Yönlü AES-256-GCM taşıyıcısı; iki anahtar çizelgesi yalnızca bir kez genişletilir ve `Rc` aracılığıyla tüm delik açma soketlerine paylaştırılır.

### Port havuzu ve aday profili

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Genel ağ ve kaplama ağına ait v4/v6 eşzamanlı kanalları bağlar ve STUN yansımasını tamamlar.
- `SharedBootPool`: Daemon'un STUN eşlemelerini, yerel ağ kartı görünümünü ve dinleme portlarını önbelleğe alır; `fetch_refresh` / `apply_refresh` kilitsiz arka plan artımlı yenilemeyi destekler.
- Ağ geçidi port eşlemesi: Başlangıçta varsayılan ağ geçidini algılar, RFC 6886 NAT-PMP / RFC 6887 PCP uyarınca UDP/TCP kiralamaları talep eder, kiralamaları arka planda kira süresine göre yeniler ve yıkım sırasında serbest bırakır. Her istek kısa bir zaman aşımıyla yapılır; ağ geçidi yoksa veya CI ortamındaysa önyüklemeyi engellemez.

### Bağlantı kurma, çoğullama ve dolaşma

- `boot_client_p2p` / `boot_server_p2p`: Tek oturumlu eşler arası çift yığın bağlantı kurma ve arka planda delik açma sıcak toplaması.
- `boot_mux_client` / `mux_daemon_spray`: Paylaşılan daemon portu üzerinden çok oturumlu karıştırılmış bağlantı kurma, simetrik NAT ile eşgüdümlü püskürtme ve TCP eşzamanlı açma (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Ağ değişiminden sonra yeni UDP portuyla mevcut çoklu yol oturumlarını yoklar ve taşır.
