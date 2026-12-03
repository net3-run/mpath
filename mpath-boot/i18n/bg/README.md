# Двойно-стеково пробиване и мултипътен бутстрап

`mpath-boot` извлича процеса за установяване на връзка на мултипътно приложение като самостоятелен бутстрап слой: STUN отразяване, паралелно пробиване през четири канала (публична и overlay/вътрешна мрежа), UDP надпрева, едновременно отваряне на TCP и роуминг при смяна на порт при загуба на мрежа – споделен между [msync](https://atomgit.com/net3/mpath/tree/main/msync) и [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

В основата се използват [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) и [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Клиентът прилага паралелен fallback според RFC 8305: 200 ms след старт на UDP пробиването едновременно се избират всички TCP кандидати – първият успешен печели; при блокиране на UDP не се чака целия прозорец за пробиване. Профилът на кандидатите първо сканира локалните интерфейси; при липса на публичен или ULA IPv6 адрес v6 STUN се пропуска.

## Използване и интерфейс

```rust
//! Илюстрира изграждането на общ преглед на портове, двойно-стеков профил на кандидати и явен/обфускиран транспортен носител.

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
    // Събира общите четири UDP канала и TCP портовете за изслушване
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Изгражда профил на пробиване спрямо видимия IP на срещната страна и извлича списъците с UDP/TCP адреси
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Нулев конфигурационен явен или обфускиран носител за последващо установяване на връзка
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Транспортни носители

- `PlainCarrier`: директен явен UDP/TCP транспорт чрез `HioLink`.
- `ObfsCarrier`: прилагане на `ObfsLink` към всяка UDP/TCP подпътека, съвместимо с демултиплексация на споделени портове.
- `AeadCarrier`: насочен AES-256-GCM носител – двете ключови програми се разширят само веднъж и се споделят чрез `Rc` за всички сокове за пробиване.

### Пул от портове и профил на кандидати

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: свързване на паралелни v4/v6 канали за публична и overlay мрежа и изпълнение на STUN отразяване.
- `SharedBootPool`: кешира STUN мапинга на демона, локалния преглед на мрежовите карти и портовете за изслушване; `fetch_refresh` / `apply_refresh` позволяват безключово фоново инкрементно обновяване.
- Мапинг на портове през гейтвей: при стартиране се изследва първичният гейтвей, според RFC 6886 NAT-PMP / RFC 6887 PCP се искат лизинги за UDP/TCP, във фонов режим се обновяват според срока и се освобождават при разрушаване. Всяка заявка има кратък тайм-аут; при липса на гейтвей или в CI среда бутстрапът не се блокира.

### Установяване на връзка, реизползване и роуминг

- `boot_client_p2p` / `boot_server_p2p`: двойно-стеково p2p установяване на връзка за едно сесия и топло сливане на фоновите пробивания.
- `boot_mux_client` / `mux_daemon_spray`: мултиплексно обфускирано установяване на връзка върху споделен демон порт, координирано изхвърляне при симетричен NAT и едновременно отваряне на TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: след смяна на мрежата – проучване с нов UDP порт и миграция на съществуващата мултипътна сесия.
