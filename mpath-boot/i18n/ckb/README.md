# پەلکێنی دووکێشە و پێشکێشانی چەند-ڕێگا

`mpath-boot` پرۆسەسەی دامەزراندنی پەیوەندیی ئەپڵیکەیشنی چەند-ڕێگایانە ڕاکێشایە بۆ قووڵایەکی سەربەخۆی پێشکێشان: هەڵاتنی STUN، پەلکێنی چوار-کاناڵی هاوکات بۆ تۆڕی گشتی و تۆڕی ڕووبار/ناوخۆیی، بەرەسمانەوەی UDP، کردنەوەی هەم-کاتی TCP و گەڕان بە گۆڕینی پۆرت لە کاتی قەترەندانی تۆڕ، بۆ بەکارهێنانی هاوبەشی [msync](https://atomgit.com/net3/mpath/tree/main/msync) و [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

لە ئاستی بنچینەیی [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)، [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)، [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) و [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) بەکاردێن.

کلایەنت بەپێی RFC 8305 بە شێوەیەکی هاوکاتەکی پەنای ڕەوانە دەکات: پەلکێنی UDP دوای 200 ms لە سەرکێت هەمان کاتدا هەموو کاندیدی TCP دەبەخشێت، یەکەم کە سەرکەوت هەڵدەگیرێت، ئەگەر UDP قەترەندابێت چاوەڕوانی هەموو پەلکێن-یەکێک ناکات. پرۆفایلی کاندید سەرەتا ڕووەستینەوەی ئینتەرفەیسەکانی کۆمپیوتەری بنەڕەدی دەکات، ئەگەر ئایپی گشتی یان IPv6-ی ULA مەوجوود نەبێت، STUN-ی v6 بەدیهەڵدەرێت.

## بەکارهێنان و ڕووکار

```rust
//! نموونەی دروستکردنی ڕوونماوی پۆرتی هاوبەش، پرۆفایلی کاندیدی دووکێشە و ڕەوتی ئاشکرا/پەرتوودار.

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
    // کۆگایکردنی چوار-ڕەوەندی UDP-ی هاوبەش و پۆرتی گوێگرتنی TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // دروستکردنی پرۆفایلی کاندیدی پەلکێن بۆ ئایپی ڕوونی ڕووبەر، و وەرگرتنی لیستی ناونیشانی UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // ڕەوتی ئاشکرا یان پەرتوودار بەبێ ڕێکخستن بۆ هەڵبژاردنی دامەزراندنی پەیوەندیی داهاتووش
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ڕەوتی گواستنەوە

- `PlainCarrier`：گواستنەوەی UDP/TCP-ی ئاشکرا بەبەکارهێنانی ڕاستەوخۆی `HioLink`.
- `ObfsCarrier`：بۆ هەر ڕێڕەوی بچووکێکی UDP/TCP، `ObfsLink` لێیە دەیەخێنێتەوە، گونجاندن بۆ جیابوونەوەی پۆرتی هاوبەش.
- `AeadCarrier`：ڕەوتی AES-256-GCM-ی ئارامەندە، دوو سیستەمی کلیل تەنیا جارێک فراوان دەکرێت و بە `Rc` هاوبەش دەکرێت بۆ هەموو سۆکێتی پەلکێن.

### پۆلی پۆرت و پرۆفایلی کاندید

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`：بستنی کاناڵەکانی v4/v6-ی هاوکات بۆ تۆڕی گشتی و تۆڕی ڕووبار، و تەواوکردنی هەڵاتنی STUN.
- `SharedBootPool`：خەزنکردنی نەخشەی STUN-ی ڕاگرتنی، ڕوونماوی کارتی خەڵاتی ناوخۆیی و پۆرتی گوێگرتن؛ `fetch_refresh` / `apply_refresh` پشتڕاستکردنەوەی زیادەکاریی پاشەوە بەبێ قوفڵ.
- نەخشاندنی پۆرتی گەیەر: لە کاتی دەستپێکداندا گەیەری بنەڕەت دەدۆزێتەوە، بەپێی RFC 6886 NAT-PMP / RFC 6887 PCP داوای کرایەی UDP/TCP دەکات، لە پاشەوە بەپێی ماوەی کرایە نوێی دەکاتەوە و لە کاتی بڕینەوە ئازاد دەکاتەوە. هەر داواکاریکە خاوەنی کاتەقەترەندی کورتە، ئەگەر گەیەری نەبێت یان لە ژووری CI، پێشکێشان قەترەنادەکرێت.

### دامەزراندنی پەیوەندی، دووبارە بەکارهێنان و گەڕان

- `boot_client_p2p` / `boot_server_p2p`: دامەزراندنی پەیوەندیی پۆینت-تۆ-پۆینی دووکێشەی یەک-سێشەن و هاوکردنی گەرمی پەلکێنی پشت.
- `boot_mux_client` / `mux_daemon_spray`: دامەزراندنی پەیوەندیی چەند-سێشەنی پەرتوودار لەسەر پۆرتی ڕاگرتنی هاوبەش، تەقانی هاوبەشی NAT-ی هاوسەما و کردنەوەی هەم-کاتی TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: دوای گۆڕانی تۆڕ، پشکنین بە پۆرتێکی نوێی UDP و ڕەوانەکردنی سێشەنی چەند-ڕێگایانەی ئێستایە.
