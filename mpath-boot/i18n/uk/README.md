# Двостекове пробиття NAT та багатошляхова ініціалізація

`mpath-boot` виносить процес встановлення з’єднань багатошляхових застосунків в окремий рівень ініціалізації для спільного використання [msync](https://atomgit.com/net3/mpath/tree/main/msync) і [bbb](https://atomgit.com/net3/mpath/tree/main/bbb): STUN-рефлексія, паралельне пробиття NAT через чотири канали в публічній та оверлейній/внутрішній мережах, UDP-гонка, одночасне відкриття TCP і роумінг зі зміною порту після втрати мережі.

На нижчому рівні використовуються [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) і [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Клієнт реалізує паралельний механізм резервування за RFC 8305: через 200 ms після початку пробиття NAT по UDP він одночасно встановлює з’єднання з усіма TCP-кандидатами, і перемагає той, хто успішно завершиться першим; якщо UDP заблоковано, очікування всього вікна пробиття NAT більше не потрібне. Профіль кандидатів спочатку сканує локальні інтерфейси й пропускає STUN для IPv6, якщо немає публічної IPv6-адреси або адреси IPv6 ULA.

## Використання та інтерфейси

```rust
//! Демонструє створення подання спільного порту, двостекового профілю кандидатів та відкритих/обфускованих носіїв.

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
    // Зведення спільних UDP-портів чотирьох каналів і TCP-порту прослуховування
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Створення профілю кандидатів для пробиття NAT на основі IP-адрес, які бачить віддалений вузол, та вилучення списків адрес UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Відкриті або обфусковані носії без конфігурації, які можна обрати для подальшого встановлення з’єднання
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Транспортні носії

- `PlainCarrier`: безпосередньо використовує незашифрований транспорт UDP/TCP від `HioLink`.
- `ObfsCarrier`: застосовує `ObfsLink` до кожного підшляху UDP/TCP, адаптуючи його до демультиплексування на спільному порту.
- `AeadCarrier`: носій AES-256-GCM із розділенням за напрямками; обидва розклади ключів розгортаються лише один раз, а `Rc` надає до них спільний доступ усім сокетам для пробиття NAT.

### Пул портів і профіль кандидатів

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: прив’язують паралельні канали IPv4/IPv6 у публічній та оверлейній мережах і виконують STUN-рефлексію.
- `SharedBootPool`: кешує STUN-відображення демона, подання локальних мережевих інтерфейсів і порти прослуховування; `fetch_refresh` / `apply_refresh` підтримують фонове інкрементне оновлення без використання блокувань.
- Відображення портів на шлюзі: під час запуску одразу виявляється шлюз за замовчуванням, надсилається запит на оренду портів UDP/TCP відповідно до RFC 6886 NAT-PMP / RFC 6887 PCP, у фоновому режимі оренда подовжується відповідно до її терміну та звільняється під час знищення об’єкта. Кожен запит має короткий час очікування, тому за відсутності шлюзу або в середовищі CI ініціалізація не блокується.

### Встановлення з’єднання, мультиплексування та роумінг

- `boot_client_p2p` / `boot_server_p2p`: встановлення односесійного двостекового однорангового з’єднання та фонове пробиття NAT зі швидкою конвергенцією.
- `boot_mux_client` / `mux_daemon_spray`: встановлення багатосесійних обфускованих з’єднань на спільному порту демона, координована розсилка по портах для симетричного NAT і одночасне відкриття TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: після перемикання мережі виконує зондування через новий UDP-порт і переносить на нього наявну багатошляхову сесію.
