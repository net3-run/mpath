# Երկհատյարկ դուռերի բացում և բազմաճանապարհ ծանրավառում

`mpath-boot`-ը բազմաճանապարհ հավելվածների կապի ձևավորման ամբողջ գործընթացը անջատում է անկախ ծանրավառման շերտում. STUN արտացոլում, հանրային և վերուղղված/ներքին ցանցերի չորս խողոցներով համաժամանակյա դուռերի բացում, UDP մարաթոն, TCP-ի համաժամանակյա բացում և ցանցի ընդհատման դեպքում դռան փոփոխությամբ անցում, որն օգտագործվում է [msync](https://atomgit.com/net3/mpath/tree/main/msync) և [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) հավելվածների կողմից։

Արդյունավետ շերտում օգտագործվում են [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) և [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) փաթեթները։

Կլայենթը RFC 8305-ի համաձայն համաժամանակյա հետակայք է կատարում. UDP դուռերի բացման 200 մս-անոց ժամանակահատվածից հետո միաժամանակ կապ է հաստատվում բոլոր TCP թեկնածուների հետ, իսկ ամենահաջողվածը հաղթող է ընտրվում. UDP-ն խափանված դեպքում ամբողջական բացման պաշտոնավայրը սպասելու անհրաժեշտությունը չկա։ Թեկնածուի պրոֆիլը նախ սուրճանում է տեղական ինտերֆեյսները, հանրային կամ ULA IPv6 չգտնվել դեպքում v6 STUN-ը հանձնարարվում է։

## Օգտագործում և ինտերֆեյս

```rust
//! Ցույց է տալիս ընդհանուր դռան տեսքի, երկհատյարկ թեկնածուի պրոֆիլի և զուտ/խոտոված թրանսպորտների կառուցումը։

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
    // Ընդհանուր չորս խողոցանոց UDP դուռերի և TCP հաճախորդության դռան գումարային ցուցակ
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Հակառակ կողմի տեսանելի IP-ի համար կառուցված դուռերի բացման թեկնածուի պրոֆիլ, ինչպես նաև UDP/TCP հասցեների ցանկի արտահանում
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Հետագա կապի ձևավորման համար նախատեսված անցանց զուտ կամ խոտոված թրանսպորտ
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Թրանսպորտային միջավայր

- `PlainCarrier`՝ ուղղակիորեն `HioLink`-ի զուտ UDP/TCP թրանսպորտ։
- `ObfsCarrier`՝ յուրաքանչյուր UDP/TCP ենթաճանապարհին `ObfsLink`-ի կիրառում, ընդհանուր դռան վերափոխման համատեղություն։
- `AeadCarrier`՝ ուղղված AES-256-GCM թրանսպորտ, երկու բանալիների ժամանակացույցը մեկ անգամ է ընդլայնվում և `Rc`-ով միացվում բոլոր դուռերի բացման ցանցային շինվածքներին։

### Դռան ավազ և թեկնածուի պրոֆիլ

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`՝ հանրային և վերուղղված ցանցերի v4/v6 համաժամանակյա խողոցների կապ, ինչպես նաև STUN արտացոլման ավարտ։
- `SharedBootPool`՝ վերահսկիչ գործընթացի STUN ճարպերի, տեղական ցանցային քարտերի տեսքի և հաճախորդության դռան մշտափոխում. `fetch_refresh` / `apply_refresh` աջակցում են արգելքի առանց ֆոնային անցանցի փոփոխություն։
- Դարպասի դռան համապատասխանություն՝ միացման ժամանակ անմիջապես զննվում է չափազանց դարպասը, RFC 6886 NAT-PMP / RFC 6887 PCP ըստ UDP/TCP վարձքի հայտագրվում է, ֆոնային վարձքի ամենավաճի փոփոխություն և ոչնչացման ժամանակ ազատում. Յուրաքանչյուր հարցումը կարճ ժամանակագրություն ունի, դարպասի ամբողջական պայմաններում կամ CI միջավայրում ծանրավառումը չի խափանվում։

### Կապի ձևավորում, վերափոխում և անցում

- `boot_client_p2p` / `boot_server_p2p`՝ մեկ նիստի կետ-տո-կետ երկհատյարկ կապի ձևավորում և ֆոնային դուռերի բացման տաք հավաքագրում։
- `boot_mux_client` / `mux_daemon_spray`՝ ընդհանուր վերահսկիչ դռան վրա բազմանիստ խոտոված կապի ձևավորում, սիմետրիկ NAT-ի համատեղ ճնշում և TCP-ի համաժամանակյա բացում (`obfs_tcp_sim_open`)։
- `roam_obfs_udp`՝ ցանցի փոփոխությանց հետո նոր UDP դուռով զննում և գործող բազմաճանապարհ նիստի փոփոխում։
