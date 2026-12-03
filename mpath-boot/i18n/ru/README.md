# Двухстековый пробив и многопутевой бутстрапинг

`mpath-boot` выносит процесс установления соединения многопутевых приложений в отдельный слой бутстрапинга: STUN-отражение, параллельный пробив по четырём каналам публичной и оверлейной/внутренней сети, UDP-гонка, одновременное открытие TCP и роуминг со сменой порта при потере сети — совместно используется [msync](https://atomgit.com/net3/mpath/tree/main/msync) и [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

В основе используются [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) и [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Клиент выполняет параллельный фолбэк согласно RFC 8305: через 200 мс после старта UDP-пробива одновременно подключается ко всем TCP-кандидатам, выигрывает первый успешно подключившийся; при блокировке UDP больше не ждёт всё окно пробива. Профиль кандидатов сначала сканирует локальные интерфейсы; при отсутствии публичного или ULA IPv6 пропускает v6 STUN.

## Использование и интерфейс

```rust
//! Демонстрация построения представления общего порта, двухстекового профиля кандидатов, а также открытого/обфусцированного носителя.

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
    // Сводные общие четырёхканальные UDP-порты и TCP-порт прослушивания
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Построение профиля кандидатов для пробива по видимому для пира IP, а также извлечение списков UDP/TCP-адресов
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Неконфигурируемый открытый или обфусцированный носитель для последующего выбора при установлении соединения
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Транспортные носители

- `PlainCarrier`: напрямую использует открытый UDP/TCP-транспорт `HioLink`.
- `ObfsCarrier`: применяет `ObfsLink` к каждому UDP/TCP-подпути и адаптирован к демультиплексированию общего порта.
- `AeadCarrier`: направленный носитель AES-256-GCM; два набора расписаний ключей расширяются только один раз и совместно используются через `Rc` всеми сокетами пробива.

### Пул портов и профиль кандидатов

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: привязывают параллельные v4/v6-каналы публичной и оверлейной сети и выполняют STUN-отражение.
- `SharedBootPool`: кеширует STUN-сопоставления демона, представление локальных сетевых интерфейсов и порты прослушивания; `fetch_refresh` / `apply_refresh` поддерживают фоновое инкрементальное обновление без блокировок.
- Отображение портов шлюза: при запуске сразу обнаруживает шлюз по умолчанию, запрашивает аренду UDP/TCP по RFC 6886 NAT-PMP / RFC 6887 PCP, в фоне продлевает аренду в соответствии с её сроком и освобождает при уничтожении. Каждый запрос имеет короткий таймаут; при отсутствии шлюза или в среде CI бутстрапинг не блокируется.

### Установление соединения, мультиплексирование и роуминг

- `boot_client_p2p` / `boot_server_p2p`: двухстековое P2P-установление соединения для одной сессии и горячее агрегирование фонового пробива.
- `boot_mux_client` / `mux_daemon_spray`: обфусцированное установление соединения для нескольких сессий на общем порту демона, координированный спрей через симметричный NAT и одновременное открытие TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: после переключения сети обнаруживает через новый UDP-порт и переносит существующие многопутевые сессии.
