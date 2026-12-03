# Қос стекте тесу және көпжолды бастапқы жүктеу

`mpath-boot` көпжолды қосымшалардың байланыс орнату процесін дербес бастапқы жүктеу қабатына шығарады: STUN рефлексиясы, жалпыға ортақ желі мен оверлей/ішкі желі арқылы төрт арнаны параллель тесу, UDP жарысы, TCP бір мезгілде ашу және желі үзілгенде порт ауыстырып роуминг жасау мүмкіндіктерін [msync](https://atomgit.com/net3/mpath/tree/main/msync) пен [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) ортақ пайдалануға ұсынады。

Негізінде [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) және [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) пайдаланылады。

Клиент RFC 8305 бойынша параллель кері ауысуды орындайды: UDP тесу басталғаннан 200 ms кейін барлық TCP кандидаттарға бір мезгілде қоңырау шалады, алғаш сәтті болғаны жеңеді, UDP бұғатталғанда тесу терезесінің толық аяқталуын енді күтпейді. Кандидат профилі алдымен жергілікті интерфейстерді сканерлейді, жалпыға ортақ немесе ULA IPv6 болмаса, v6 STUN өткізіп жібереді。

## Пайдалану және интерфейстер

```rust
//! Ортақ порт көрінісін, қос стек кандидат профилін және ашық мәтін/обфускация тасымалдаушысын құруды көрсетеді。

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
    // Ортақ пайдаланылатын төрт арналы UDP порттары мен TCP тыңдау портын жинақтайды
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Қарсы жаққа көрінетін IP үшін тесу кандидат профилін құрып, UDP/TCP мекенжай тізімдерін шығарады
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Кейінгі байланыс орнатуға таңдауға арналған нөлдік конфигурациялы ашық мәтін немесе обфускация тасымалдаушысы
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Тасымалдаушылар

- `PlainCarrier`: `HioLink` арқылы ашық мәтін UDP/TCP тасымалын тікелей пайдаланады。
- `ObfsCarrier`: әр UDP/TCP ішкі жолына `ObfsLink` қолданып, ортақ портты демультиплекстеуге бейімдейді。
- `AeadCarrier`: бағыттық AES-256-GCM тасымалдаушысы, екі кілт кестесі тек бір рет кеңейтіліп, `Rc` арқылы барлық тесу сокеттеріне ортақ пайдалануға беріледі。

### Порттар пулы және кандидат профилі

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: жалпыға ортақ желі мен оверлей желісіндегі v4/v6 параллель арналарын байланыстырып, STUN рефлексиясын аяқтайды。
- `SharedBootPool`: демонның STUN сәйкестендірулерін, жергілікті желі адаптерлері көрінісі мен тыңдау порттарын кэштейді; `fetch_refresh` / `apply_refresh` құлыпсыз фондық инкременттік жаңартуды қолдайды。
- Шлюз портын сәйкестендіру: іске қосылғанда әдепкі шлюзді дереу анықтап, RFC 6886 NAT-PMP / RFC 6887 PCP бойынша UDP/TCP жалдауларын сұрайды, фонда жалдау мерзіміне сай ұзартып отырады және деструктор орындалғанда босатады. Әр сұрауға қысқа тайм-аут қойылады, шлюз болмағанда немесе CI ортасында бастапқы жүктеу бұғатталмайды。

### Байланыс орнату, мультиплекстеу және роуминг

- `boot_client_p2p` / `boot_server_p2p`: бір сессиялы P2P қос стек байланысын орнату және фондағы тесу нәтижелерін ыстық түрде біріктіру。
- `boot_mux_client` / `mux_daemon_spray`: ортақ демон портындағы көп сессиялы обфускацияланған байланыс орнату, симметриялық NAT кезінде үйлестірілген порт шашырату және TCP бір мезгілде ашу (`obfs_tcp_sim_open`)。
- `roam_obfs_udp`: желі ауыстырылғаннан кейін жаңа UDP порты арқылы зондтап, қолданыстағы көпжолды сессияны көшіреді。
