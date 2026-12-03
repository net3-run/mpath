# Кушидани сӯроб дуқатла ва андохшан чонумӯна

`mpath-boot` раванди бунёди пайвасткунии барномаҳои чонумӯнаро ба қабати мустақили андохшан ҷудо мекунад: инъикоси STUN, чоркналӣ ҳамзамони кушидани сӯроб дар шабакаи ҷамъиятӣ ва оверлей/дохилӣ, мусобиқаи UDP, кушодаи ҳамзамони TCP ва гузариш бо тағйири порт ҳангоми қатъшудани шабака, ки барои [msync](https://atomgit.com/net3/mpath/tree/main/msync) ва [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) иштирокӣ аст.

Қабати поёнӣ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ва [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)-ро истифода мебарад.

Клиент тибқи RFC 8305 пасфолҳои ҳамзамон: пас аз оғози кушидани сӯроб бо UDP, баъд аз 200 ms ҳамзамон ба ҳамаи намоёндоҳои TCP мазоҳот мекунад, аввалин муваффақ ғолиб мешавад, вақте UDP маҳдуд шудааст, тамоми паҳнои муддати кушиданро интизор намемонад. Профили намоёндо аввал интерфесҳои маҳаллӣ-ро скан мекунад; агар IP-и ҷамъиятӣ ё ULA IPv6 набошад, STUN-и v6-ро пас мегузорад.

## Истифода ва интерфейс

```rust
//! Намоиши сохтани диди портҳои иштирокӣ, профили намоёндои дуқатла ва боркунакии ошкор/ғамхунӣ.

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
    // Ҷамъбасти чоркналӣ портҳои UDP-и иштирокӣ ва портҳои гӯшкунӣ TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Бунёди профили намоёндои кушидан барои IP-и дидани ҷони муқобил ва истихроҷи рӯйхати суроғаҳои UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Боркунакии бидуни созмондиҳии ошкор ё ғамхунӣ барои интихоб дар пайвастҳои минбаъда
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Боркунакии интиқол

- `PlainCarrier`: безарари `HioLink` интиқоли ошкори UDP/TCP-ро истифода мебарад.
- `ObfsCarrier`: ба ҳар як зерумӯнаи UDP/TCP `ObfsLink`-ро татбиқ мекунад, ки бо тақсимкунии порти иштирокӣ мутобиқ аст.
- `AeadCarrier`: боркунакии самтдои AES-256-GCM; ду ҷадвали калид танҳо як бор васеъ карда мешавад ва тавассути `Rc` ба ҳамаи сокетҳои кушидани сӯроб иштирокӣ мешавад.

### Пули портҳо ва профили намоёндо

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: пайвасти каналҳои ҳамзамони v4/v6-и ҷамъиятӣ ва оверлейро анҷом медиҳад ва инъикоси STUN-ро комил мекунад.
- `SharedBootPool`: нақли STUN-и даемон, диди NIC-и маҳаллӣ ва портҳои гӯшкунӣ-ро нигоҳ медорад; `fetch_refresh` / `apply_refresh` навсари зери-заминаи афзуда бидуни қулф-ро дастгирӣ мекунад.
- Омори порти гейтвей: ҳангоми оғоз гейтвеи пешфарзро санҷиш мекунад, тибқи RFC 6886 NAT-PMP / RFC 6887 PCP илтимосҳои ҷароияи UDP/TCP-ро мекунад, дар зери-замина тибқи давраи ҷароия навсозӣ мекунад ва ҳангоми вайроншавӣ озод мекунад. Ҳар илтимос вақти интизории кӯтоҳ дорад; агар гейтвей набошад ё муҳити CI бошад, андохшан маҳдуд намешавад.

### Пайвасткунӣ, истифодаи дубора ва гузариш

- `boot_client_p2p` / `boot_server_p2p`: пайвасти дуқатлаи P2P-и ягона сессия ва ҷамъбасти гармии кушидани зери-замина.
- `boot_mux_client` / `mux_daemon_spray`: пайвасткунии чан-сессияи ғамхунӣ дар порти иштироки даемон, партоби мувазифаии NAT-и симметрӣ ва кушодаи ҳамзамони TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: пас аз ивазкунии шабака бо порти нави UDP санҷиш мекунад ва сессияҳои мавҷудаи чонумӯнаро интиқол медиҳад.
