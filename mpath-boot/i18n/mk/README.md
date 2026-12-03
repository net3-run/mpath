# Двоен-stack пробивање и мултипатево бутирање

`mpath-boot` го издвојува процесот на воспоставување врска за мултипатеви апликации во независен слој за бутирање: STUN рефлексии, паралелно пробивање преку четири канали (јавна, прекривачка и внатрешна мрежа), UDP натпревар, TCP истовремено отворање и роаминг со смена на порт при губење на мрежа — заеднички за [msync](https://atomgit.com/net3/mpath/tree/main/msync) и [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Подрачно користат [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) и [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Клиентот применува паралелен повраток по RFC 8305: по стартот на UDP пробивање, по 200 ms истовремено се јавува на сите TCP кандидати; првиот што успеа победува, а кога UDP е блокиран, веќе не чека цел прозорец за пробивање. Профилот на кандидати прво скенира локални интерфејси; кога нема јавна или ULA IPv6 адреса, v6 STUN се заобиколува.

## Користење и интерфејси

```rust
//! Демо за конструирање на споделен приказ на портови, двоен-stack профил на кандидати и рамокрилен/збунет носител.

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
    // Збирка на заедничките четири-линиски UDP портови и TCP порт за слушање
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Конструирање профил на кандидати за пробивање кон видливата IP на контра-партнерот, со извлекување на UDP/TCP адресни листи
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Нула-конфигурациски рамокрилен или збунет носител за понатамошно користење при воспоставување врска
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Носители за пренос

- `PlainCarrier`: директно рамокрилено UDP/TCP преносување преку `HioLink`.
- `ObfsCarrier`: секоја UDP/TCP под-патека се обработува со `ObfsLink`, адаптирано за демултиплексирање на споделен порт.
- `AeadCarrier`: насочен AES-256-GCM носител; двата клучови се планираат само еднаш и се споделуваат преку `Rc` на сите сокови за пробивање.

### Портски пул и профил на кандидати

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: врзување на паралелни v4/v6 канали за јавна и прекривачка мрежа и завршување на STUN рефлексија.
- `SharedBootPool`: кешира STUN мапирања на демон процесот, локален приказ на мрежни картички и порта за слушање; `fetch_refresh` / `apply_refresh` овозможуваат без-лок инкрементално освежување во позадина.
- Мапирање на порт на gateway: при старт се детектира дефолтниот gateway, по RFC 6886 NAT-PMP / RFC 6887 PCP се бараат UDP/TCP дозволи, во позадина се обновуваат според рокот на дозвола и се ослободуваат при деконструција. Секоја побарувања има краток тајмаут; без gateway или во CI средина не се блокира бутирањето.

### Воспоставување врска, повторно користење и роаминг

- `boot_client_p2p` / `boot_server_p2p`: единечна p2p двоен-stack врска и топло агрегирање на позадинско пробивање.
- `boot_mux_client` / `mux_daemon_spray`: многу-сесијско збунето воспоставување на споделен демон порт, координиран симетричен NAT спреј и TCP истовремено отворање (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: по префрлање на мрежа, новиот UDP порт се користи за пробијање и миграција на постојните мултипатеви сесии.
