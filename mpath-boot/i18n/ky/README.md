# Эки стекте NAT тешүү жана көп жолдуу жүктөө

`mpath-boot` көп жолдуу колдонмолордун байланыш орнотуу процессин өзүнчө жүктөө катмарына бөлүп чыгарат: STUN рефлексиясы, коомдук тармакта жана оверлей/ички тармакта төрт канал боюнча параллелдүү NAT тешүү, UDP жарышы, TCPни бир эле учурда ачуу жана тармак үзүлгөндө порт алмаштыруу аркылуу роуминг; аны [msync](https://atomgit.com/net3/mpath/tree/main/msync) менен [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) тең колдонот.

Негизинде [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) жана [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) колдонулат.

Клиент RFC 8305 боюнча параллелдүү артка кайтууну колдонот: UDP аркылуу NAT тешүү башталгандан 200 ms кийин бардык TCP талапкерлерине бир эле учурда чалуу башталат, алгач ийгиликке жеткени тандалат; UDP бөгөлгөндө NAT тешүү терезесинин толук мөөнөтү күтүлбөйт. Талапкерлердин профилин түзүүдө адегенде жергиликтүү интерфейстер сканерденет, коомдук же ULA IPv6 дареги жок болсо, v6 STUN өткөрүлүп коюлат.

## Колдонуу жана интерфейстер

```rust
//! Бөлүшүлгөн порттун көрүнүшүн, эки стектеги талапкерлердин профилин жана ачык тексттик/обфускацияланган ташуучуларды түзүүнү демонстрациялайт.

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
    // Бөлүшүлгөн төрт тилкелүү UDP портторун жана TCP угуу портун жыйнайт
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Каршы тарапка көрүнгөн IP үчүн NAT тешүү талапкерлеринин профилин түзөт жана UDP/TCP даректеринин тизмесин алат
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Кийин байланыш орнотууда тандоо үчүн нөлдүк конфигурациялуу ачык тексттик же обфускацияланган ташуучулар
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Транспорттук ташуучулар

- `PlainCarrier`: `HioLink` негизиндеги ачык тексттик UDP/TCP транспортун түз колдонот.
- `ObfsCarrier`: ар бир UDP/TCP субжолун `ObfsLink` менен ороп, бөлүшүлгөн портто демультиплексациялоого ылайыкташтырат.
- `AeadCarrier`: багыттык AES-256-GCM ташуучусу; эки ачкыч расписаниеси бир гана жолу кеңейтилет жана `Rc` аркылуу бардык NAT тешүү сокеттери менен бөлүшүлөт.

### Порттордун пулу жана талапкерлердин профили

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: коомдук тармактагы жана оверлей тармактагы v4/v6 параллелдүү каналдарын байлап, STUN рефлексиясын аткарат.
- `SharedBootPool`: демондун STUN маппингдерин, жергиликтүү тармак карталарынын көрүнүшүн жана угуу портторун кештейт; `fetch_refresh` / `apply_refresh` кулпусуз фондук инкременталдуу жаңыртууну колдойт.
- Шлюздө порт маппинги: ишке кирген замат демейки шлюз аныкталат, RFC 6886 NAT-PMP / RFC 6887 PCP боюнча UDP/TCP ижаралары суралат, фондо ижара мөөнөтүнө жараша узартылат жана деструктордо бошотулат. Ар бир сурамдын тайм-ауту кыска, шлюз болбосо же CI чөйрөсүндө жүктөө бөгөлбөйт.

### Байланыш орнотуу, мультиплекстөө жана роуминг

- `boot_client_p2p` / `boot_server_p2p`: бир сеанстагы түз-түз эки стектик байланышты орнотуу жана фондо NAT тешүү аркылуу ысык конвергенция.
- `boot_mux_client` / `mux_daemon_spray`: бөлүшүлгөн демон портунда көп сеанстуу обфускацияланган байланыш орнотуу, симметриялуу NATта координацияланган чачуу жана TCPни бир эле учурда ачуу (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: тармак алмаштырылгандан кийин жаңы UDP порту аркылуу зонддоп, учурдагы көп жолдуу сеансты көчүрөт.
