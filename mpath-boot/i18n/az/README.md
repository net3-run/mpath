# Çift yığın deşik açma və çoxmənzilli bootstrap

`mpath-boot` çoxmənzilli tətbiqlərin bağlantı quruluş axınını müstəqil bootstrap təbəqəsinə ayırır: STUN əksolması, ictimai və örtüç/daxili şəbəkələrdən dörd kanallı paralel deşik açma, UDP yarışması, TCP eyni vaxtda açılma və şəbəkə kəsilməsi zamanı port dəyişməsi ilə köçürmə; [msync](https://atomgit.com/net3/mpath/tree/main/msync) və [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) tərəfindən ortaq istifadə olunur.

Aşağı səviyyədə [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) və [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) istifadə olunur.

Müştəri tərəfi RFC 8305 əsasən paralel geri dönüş işlədir: UDP deşik açma startından 200 ms sonra bütün TCP namizədlərinə eyni vaxtda zəng edilir, əvvəlcə uğura çatmış qalib gəlir; UDP bloklanırsa bütün deşik açma pəncərəsinin sonuna qədər gözlənmir. Namizəd profili əvvəl yerli interfeysləri skanlayır; ictimai və ya ULA IPv6 mövcud olmadıqda v6 STUN-atlanır.

## İstifadə və interfeyslər

```rust
//! Ortak port görünüşünün, çift yığın namizəd profillinin və açıq mətn/müəmmalaşdırılmış daşıyıcının qurulmasını nümayiş etdirir.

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
    // Ortak dörd raylı UDP portları və TCP dinləmə portlarını xülasə edir
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Rəqib tərəfə görünən IP-ə görə deşik açma namizəd profilli qurur və UDP/TCP ünvan siyahılarını çıxarır
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Sonrakı bağlantı üçün seçilən konfiqurasiyasız açıq mətn və ya müəmmalaşdırılmış daşıyıcı
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Ötürmə daşıyıcıları

- `PlainCarrier`: `HioLink`-in açıq mətn UDP/TCP ötürməsini birbaşa istifadə edir.
- `ObfsCarrier`: Hər bir UDP/TCP alt-mənzilə `ObfsLink` tətbiq edir, ortaq port demultiplexing uyğunluğu.
- `AeadCarrier`: İstiqamətli AES-256-GCM daşıyıcı; iki dəst açar cədvəli yalnız bir dəfə genişləndirilir və `Rc` vasitəsilə bütün deşik açma socketlərinə ortaq paylaşılır.

### Port havuzu və namizəd profili

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: İctimai və örtüç şəbəkələrin v4/v6 paralel kanallarını bağlayır və STUN əksolmasını tamamlayır.
- `SharedBootPool`: Daemonun STUN uyğunlaşmalarını, yerli NIC görünüşünü və dinləmə portlarını keşdə saxlayır; `fetch_refresh` / `apply_refresh` qıfalsız fond artımçı yeniləməni dəstəkləyir.
- Şleddən port uyğunlaşdırması: Başlanğıcda standart şleddən aşkarlanır, RFC 6886 NAT-PMP / RFC 6887 PCP əsasən UDP/TCP lizinq tələb olunur; fond lizinq müddətinə görə yeniləmə və destruksiya zamanı azad edilmə. Hər sorğu qısa timeout ilə gəlir; şleddən və ya CI mühiti olmadıqda bootstrap bloklanmır.

### Bağlantı qurma, bəyənləmə və köçürmə

- `boot_client_p2p` / `boot_server_p2p`: Tək sessiya nöqtədən-nöqtəyə çift yığın bağlantı və fond deşik açma isti toplusu.
- `boot_mux_client` / `mux_daemon_spray`: Ortaq daemon portunda çox sessiyalı müəmmalaşdırılmış bağlantı, simmetrik NAT koordinasiyalı püskürtmə və TCP eyni vaxtda açılma (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Şəbəkə dəyişməsindən sonra yeni UDP port ilə aşkarla və mövcud çoxmənzilli sessiyanı köçür.
