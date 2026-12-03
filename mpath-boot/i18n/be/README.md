# Двухстэкавае прабіванне NAT і шматшляховая загрузка

`mpath-boot` вылучае працэс усталявання злучэнняў у шматшляховых праграмах у асобны ўзровень загрузкі: STUN-адлюстраванне, паралельнае прабіванне NAT па чатырох каналах праз публічную сетку і аверлейную/лакальную сетку, гонку UDP, адначасовае адкрыццё TCP і роўмінг са зменай порта пасля страты сеткі — для сумеснага выкарыстання [msync](https://atomgit.com/net3/mpath/tree/main/msync) і [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

На ніжнім узроўні выкарыстоўваюцца [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) і [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Кліент выконвае паралельны адкат паводле RFC 8305: праз 200 мс пасля запуску прабівання NAT па UDP адначасова ініцыюе злучэнні з усімі кандыдатамі TCP; перамагае першы паспяховы варыянт, а пры блакаванні UDP больш не чакае заканчэння ўсяго акна прабівання NAT. Пры фарміраванні профілю кандыдатаў спачатку скануюцца лакальныя інтэрфейсы; пры адсутнасці публічнага або ULA-адраса IPv6 STUN для v6 прапускаецца.

## Выкарыстанне і інтэрфейсы

```rust
//! Дэманстрацыя стварэння прадстаўлення агульных портаў, двухстэкавага профілю кандыдатаў і адкрытых/абфускаваных носьбітаў.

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
    // Збор агульных чатырохканальных UDP-портаў і TCP-порта праслухоўвання
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Пабудова профілю кандыдатаў для прабівання NAT на аснове IP-адрасоў, бачных аддаленаму боку, і здабыванне спісаў адрасоў UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Адкрыты або абфускаваны носьбіт з нулявой канфігурацыяй для выбару пры наступным усталяванні злучэння
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Транспартныя носьбіты

- `PlainCarrier`: непасрэдна выкарыстоўвае адкрыты транспарт UDP/TCP з `HioLink`.
- `ObfsCarrier`: прымяняе `ObfsLink` да кожнага падшляху UDP/TCP, забяспечваючы демультиплексаванне на агульным порце.
- `AeadCarrier`: носьбіт AES-256-GCM з улікам кірунку; абодва расклады ключоў пашыраюцца толькі адзін раз і праз `Rc` сумесна выкарыстоўваюцца ўсімі сокетамі для прабівання NAT.

### Пул портаў і профіль кандыдатаў

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: прывязваюць паралельныя каналы v4/v6 у публічнай і аверлейнай сетках і выконваюць STUN-адлюстраванне.
- `SharedBootPool`: кэшуе STUN-супастаўленні дэмана, звесткі аб лакальных сеткавых інтэрфейсах і порты праслухоўвання; `fetch_refresh` / `apply_refresh` забяспечваюць інкрэментнае фонавае абнаўленне без блакіровак.
- Праброска портаў на шлюзе: пры запуску выяўляецца шлюз па змаўчанні, згодна з RFC 6886 NAT-PMP / RFC 6887 PCP запытваюцца арэнды для UDP/TCP, у фонавым рэжыме яны прадоўжваюцца паводле тэрміну арэнды і вызваляюцца пры знішчэнні аб’екта. Кожны запыт мае кароткі тайм-аўт; пры адсутнасці шлюза або ў асяроддзі CI загрузка не блакуецца.

### Усталяванне злучэнняў, мультиплексаванне і роўмінг

- `boot_client_p2p` / `boot_server_p2p`: аднасесійнае двухстэкавае ўсталяванне злучэння паміж роўнымі вузламі і гарачая канвергенцыя фонавага прабівання NAT.
- `boot_mux_client` / `mux_daemon_spray`: шматсесійнае ўсталяванне абфускаваных злучэнняў на агульным порце дэмана, каардынаванае распыленне пакетаў для сіметрычнага NAT і адначасовае адкрыццё TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: пасля пераключэння сеткі выконвае зондаванне з дапамогай новага UDP-порта і пераносіць існуючую шматшляховую сесію.
