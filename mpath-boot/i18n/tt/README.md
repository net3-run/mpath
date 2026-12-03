# Икеле стеклы NAT тишү һәм күп юллы бутстрап

`mpath-boot` күп юллы кушымталарның бәйләнеш урнаштыру процессын мөстәкыйль бутстрап катламына аера: STUN рефлексиясе, публич челтәр һәм оверлей/эчке челтәр буенча дүрт каналда параллель NAT тишү, UDP ярышы, TCP-ны бер үк вакытта ачу, шулай ук челтәр өзелгәндә порт алыштырып роуминг; [msync](https://atomgit.com/net3/mpath/tree/main/msync) һәм [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) өчен уртак кулланыла.

Төп дәрәҗәдә [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) һәм [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) кулланыла.

Клиент RFC 8305 буенча параллель кире кайтуны куллана: UDP тишү башланганнан 200 ms соң барлык TCP кандидатларына бер үк вакытта тоташа, беренче уңышлысы җиңә, UDP блокланганда тишү тәрәзәсенең тулы вакытын көтми. Кандидатлар профиле башта җирле машина интерфейсларын сканерлый; публич яки ULA IPv6 булмаганда, v6 STUN атлап үтелә.

## Куллану һәм интерфейслар

```rust
//! Уртак портлар күренеше, икеле стеклы кандидатлар профиле һәм шифрланмаган/обфускацияләнгән ташучылар төзүне күрсәтә.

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
    // Уртак кулланылган дүрт юллы UDP портларын һәм TCP тыңлау портын җыю
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Каршы якка күренгән IP буенча NAT тишү кандидатлары профилен төзү һәм UDP/TCP адреслары исемлеген алу
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Киләсе бәйләнеш урнаштыру өчен конфигурациясез шифрланмаган яки обфускацияләнгән ташучы
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Транспорт ташучылары

- `PlainCarrier`: `HioLink` аша турыдан-туры шифрланмаган UDP/TCP тапшыру.
- `ObfsCarrier`: һәр UDP/TCP аерым юлы өчен `ObfsLink` куллана һәм уртак портта демультиплекслауга яраклаштыра.
- `AeadCarrier`: юнәлешле AES-256-GCM ташучысы; ике ачкыч тәртибе бер генә тапкыр киңәйтелә һәм `Rc` аша барлык NAT тишү сокетларына уртак куллануга бирелә.

### Портлар пулы һәм кандидатлар профиле

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: публич челтәр һәм оверлей челтәренең v4/v6 параллель каналларын бәйли һәм STUN рефлексиясен башкара.
- `SharedBootPool`: демонның STUN чагылышларын, җирле челтәр карталары күренешен һәм тыңлау портларын кэшта саклый; `fetch_refresh` / `apply_refresh` блокировкасыз фонда өстәмә яңартуны тәэмин итә.
- Шлюзда портлар чагылышы: эшкә җибәрүдә ук килешү буенча шлюзны ачыклый, RFC 6886 NAT-PMP / RFC 6887 PCP буенча UDP/TCP арендасын сорый, фонда аренда вакыты буенча озайта һәм деструкциядә бушата. Һәр сорау кыска таймаутлы; шлюз булмаганда яки CI мохитендә бутстрап блокланмый.

### Бәйләнеш урнаштыру, мультиплекслау һәм роуминг

- `boot_client_p2p` / `boot_server_p2p`: бер сессияле P2P икеле стеклы бәйләнеш урнаштыру һәм фонда NAT тишү юлларын җылы туплау.
- `boot_mux_client` / `mux_daemon_spray`: уртак демон портында күп сессияле обфускацияләнгән бәйләнеш урнаштыру, симметрик NAT буенча координацияләнгән сәчү һәм TCP-ны бер үк вакытта ачу (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: челтәр алмашканнан соң яңа UDP порты аша тикшерә һәм бар булган күп юллы сессияне күчерә.
