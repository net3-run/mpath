# Ikki stekli NAT oʻtkazish va koʻp yoʻlli bootstrap

`mpath-boot` koʻp yoʻlli ilovalar uchun aloqa oʻrnatish jarayonini mustaqil bootstrap qatlamiga ajratadi: STUN refleksiya, ochiq va qoplov/ichki tarmoq boʻylab toʻrt kanal parallel NAT oʻtkazish, UDP poygasi, TCP bir vaqtda ochish hamda tarmoq uzilganda portni almashtirib migratsiya qilish. Bu [msync](https://atomgit.com/net3/mpath/tree/main/msync) va [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) tomonidan umumiy ishlatiladi.

Asosiy qismda [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) va [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ishlatiladi.

Mijoz tomonida RFC 8305 boʻyicha parallel qaytish qoʻllanadi: UDP oʻtkazish 200 ms oʻtgach barcha TCP nomzodlarga bir vaqtda qoʻngʻiroq qilinadi, birinchi muvaffaqiyatli boʻlgan gʻolib hisoblanadi; UDP bloklangan boʻlsa, butun oʻtkazish oynasini kutish bekor qilinadi. Nomzod profili avval mahalliy interfeyslarni skanerlaydi — ochiq IP yoki ULA IPv6 boʻlmasa, v6 STUN oʻtkazilmaydi.

## Ishlatish va interfeys

```rust
//! Umumiy portlar koʻrinishini, ikki stekli nomzod profilini hamda ochiq matn/xiralashtirilgan tashuvchini tuzishni koʻrsatadi.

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
    // Umumiy toʻrt tarmoqli UDP portlari va TCP dinom portlarini jamlash
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Qarshi tomon koʻradigan IP uchun NAT oʻtkazish nomzod profilini tuzish va UDP/TCP manzil roʻyxatlarini ajratish
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Keyingi aloqa tanlash uchun nol sozlamali ochiq matn yoki xiralashtirilgan tashuvchi
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transport tashuvchilari

- `PlainCarrier`: `HioLink` ning ochiq matnli UDP/TCP transportidan bevosita foydalanadi.
- `ObfsCarrier`: Har bir UDP/TCP qoʻsh yoʻlga `ObfsLink` qoʻllaydi, umumiy port demuksiyasiga moslashtiriladi.
- `AeadCarrier`: Yoʻnalishli AES-256-GCM tashuvchi, ikki toʻplam kalit jadvali faqat bir marta kengaytiriladi va `Rc` orqali barcha oʻtkazish soketlariga ulashiladi.

### Portlar havuzi va nomzod profili

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Ochiq va qoplov tarmogʻi uchun v4/v6 parallel kanallarni bogʻlash va STUN refleksiya qilishni yakunlash.
- `SharedBootPool`: Daemonning STUN xaritalari, mahalliy tarmoq kartasi koʻrinishi va dinom portlarini keshlaydi; `fetch_refresh` / `apply_refresh` qulfalasiz fon inkremental yangilanishini qoʻllab-quvvatlaydi.
- Shlyuz port xaritasi: Ilova ishga tushganda default shlyuz aniqlanadi, RFC 6886 NAT-PMP / RFC 6887 PCP orqali UDP/TCP ijarasi soʻraladi, fon rejimida ijara muddati yangilanadi va destruktir qilinganda chiqariladi. Har bir soʻrov qisqa vaqt limitiga ega — shlyuz yoki CI muhiti boʻlmasa, bootstrap bloklangan boʻlmaydi.

### Aloqa, qayta ishlash va migratsiya

- `boot_client_p2p` / `boot_server_p2p`: Yakor sessiya p2p ikki stekli aloqa oʻrnatish va fon NAT oʻtkazish issiq yigʻish.
- `boot_mux_client` / `mux_daemon_spray`: Umumiy daemon portida koʻp sessiyali xiralashtirilgan aloqa, simmetrik NAT birgalikda sachirish va TCP bir vaqtda ochish (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Tarmoq almashgandan soʻng yangi UDP port orqali tashxis qilib, mavjud koʻp yoʻlli sessiyani migratsiya qilish.
