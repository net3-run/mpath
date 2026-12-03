# Хос стекийн нүхлэлт ба олон замын ачаалал

`mpath-boot` нь олон замын програмуудын холболт үүсгэх процессыг тусдаа ачаалах давхарга болгон гарган авч, STUN-ийн тусгал, нийтийн сүлжээ болон давхар/дотоод сүлжээний дөрвөн сувгаар зэрэгцээ нүхлэлт, UDP уралдаан, TCP-ийн зэрэгцээ нээлт, сүлжээ тасарсны дараа порт солин роуминг хийх зэрэг боломжийг [msync](https://atomgit.com/net3/mpath/tree/main/msync) болон [bbb](https://atomgit.com/net3/mpath/tree/main/bbb)-д хамтран ашиглахад зориулсан.

Суурь түвшинд [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) болон [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)-ийг ашигладаг.

Клиент RFC 8305-ийн дагуу зэрэгцээ буцах механизм ашигладаг: UDP нүхлэлт эхэлснээс хойш 200 ms-ийн дараа бүх TCP нэр дэвшигч рүү зэрэг холбогдож, хамгийн түрүүнд амжилттай холбогдсон нь сонгогдоно; UDP хаагдсан тохиолдолд нүхлэлтийн цонхны бүх хугацааг хүлээх шаардлагагүй. Нэр дэвшигчдийн профайл үүсгэхдээ эхлээд локал интерфэйсүүдийг сканнердаж, нийтийн эсвэл ULA IPv6 хаяг байхгүй бол v6 STUN-ийг алгасна.

## Ашиглалт ба интерфэйс

```rust
//! Хуваалцсан портын харагдац, хос стекийн нэр дэвшигчдийн профайл, цэвэр текст/обфускацлагдсан дамжуулагч үүсгэх жишээг харуулна.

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
    // Хамтран ашигладаг дөрвөн сувгийн UDP портууд болон TCP сонсох портыг нэгтгэнэ
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Харилцагч талд харагдах IP хаягт зориулан нүхлэлтийн нэр дэвшигчдийн профайл үүсгэж, UDP/TCP хаягуудын жагсаалтыг гарган авна
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Дараагийн холболт үүсгэхэд сонгон ашиглах, нэмэлт тохиргоо шаардагдахгүй цэвэр текст эсвэл обфускацлагдсан дамжуулагч
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Дамжуулагчид

- `PlainCarrier`: `HioLink`-ийн цэвэр текстийн UDP/TCP дамжуулалтыг шууд ашигладаг.
- `ObfsCarrier`: UDP/TCP дэд зам бүрд `ObfsLink` давхаргыг ашиглаж, хуваалцсан портын демультиплекслэлтэд тохируулдаг.
- `AeadCarrier`: чиглэл бүхий AES-256-GCM дамжуулагч бөгөөд хоёр түлхүүрийн хуваарь тус бүр зөвхөн нэг удаа өргөтгөгдөж, `Rc` ашиглан бүх нүхлэлтийн сокеттой хуваалцагдана.

### Портын сан ба нэр дэвшигчдийн профайл

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: нийтийн сүлжээ болон давхар сүлжээний v4/v6 зэрэгцээ сувгуудыг холбож, STUN-ийн тусгалыг гүйцээн биелүүлнэ.
- `SharedBootPool`: демоны STUN зураглал, локал сүлжээний картын харагдац болон сонсох портуудыг кэшлэдэг; `fetch_refresh` / `apply_refresh` нь ар талд түгжээ ашиглахгүйгээр инкрементал шинэчлэлт хийх боломжийг олгодог.
- Гарцын порт зураглал: эхлэх үедээ анхдагч гарцыг илрүүлж, RFC 6886 NAT-PMP / RFC 6887 PCP-аар UDP/TCP түрээс хүсэж, ар талд түрээсийн хугацаагаар сунгаж, объект устгагдах үед чөлөөлнө. Хүсэлт бүр богино хугацааны хязгаартай тул гарц байхгүй үед болон CI орчинд ачааллыг блоклохгүй.

### Холболт үүсгэх, мультиплекслэх ба роуминг хийх

- `boot_client_p2p` / `boot_server_p2p`: нэг сешнтэй P2P хос стекийн холболт үүсгэх ба ар талд нүхлэлтийн халуун конвергенцийг хангах.
- `boot_mux_client` / `mux_daemon_spray`: хуваалцсан демоны порт дээрх олон сешнтэй обфускацлагдсан холболт үүсгэх, симметрик NAT-ийн хамтын шүршилт ба TCP-ийн зэрэгцээ нээлт (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: сүлжээ солигдсоны дараа шинэ UDP портоор шалгаж, одоо байгаа олон замын сешнийг шилжүүлнэ.
