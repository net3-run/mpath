# ڈبل اسٹیک ہول پंचنگ اور ملٹی پیٹھ بوٹسٹریپنگ

`mpath-boot` ملٹی پیٹھ ایپلیکیشن کے کنکشن اسٹبلشمنٹ کے عمل کو ایک انحصاری بوٹسٹریپنگ لیول میں نکالتا ہے: STUN ریفلیکشن، پبلک نیٹ اور اوورلی/انٹرنل چار چینلز کی متوازی ہول پंचنگ، UDP ریسنگ، TCP سمٹائمیڈ اوپن، اور نیٹوِکرک پر پورٹ سوئچنگ روئمنگ، جو [msync](https://atomgit.com/net3/mpath/tree/main/msync) اور [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) کے لیے مشترک ہے۔

بنیادی طور پر [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)، [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)، [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) اور [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) استعمال ہوتے ہیں۔

کلاینٹ RFC 8305 کے مطابق متوازی فول بیک کرتا ہے: UDP ہول پंचنگ کے آغاز سے 200 ms بعد تمام TCP کینڈیڈیٹس پر سمٹائمنیو ڈائلنگ، پہلے کامیاب ہونے والا جیتتا ہے، UDP بلاک ہونے پر پورا پंचنگ ونڈو انتظار نہیں کیا جاتا۔ کینڈیڈیٹ پروفائل پہلے لکول انٹرفیس اسکن کرتا ہے، پبلک یا ULA IPv6 نہ ہونے پر v6 STUN سے گذر جاتا ہے۔

## استعمال اور انٹرفیس

```rust
//! مشترک پورٹ ویو، ڈبل اسٹیک کینڈیڈیٹ پروفائل اور پلین/امبسکریٹڈ کیریئر کی تشکیل کا مظہر۔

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
    // مشترک چار لین UDP پورٹس اور TCP لسننگ پورٹس کا خلاصہ
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // مخالف جانب کے قابلِ مشاہدہ IP کے خلاف پंचنگ کینڈیڈیٹ پروفائل بنانا، اور UDP/TCP ایڈریس لسٹ خارج کرنا
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // بعد میں کنکشن اسٹبلشمنٹ کے لیے منتخب کرنے کے لیے زیرو کنفیگ پلین یا امبسکریٹڈ کیریئر
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ٹرانسپورٹ کیریئرز

- `PlainCarrier`: براہِ راست `HioLink` کا پلین UDP/TCP ٹرانسپورٹ۔
- `ObfsCarrier`: ہر UDP/TCP سب پاتھ پر `ObfsLink` لگاتا ہے، مشترک پورٹ ڈی ملپلیکسنگ کے لیے مطابقت۔
- `AeadCarrier`: سمتی AES-256-GCM کیریئر، دو سیٹ کیز شیڈولنگ صرف ایک بار ایکسٹینڈ ہوتی ہے اور `Rc` ذریعے تمام پंचنگ سکیٹس میں مشترک ہوتی ہے۔

### پورٹ پول اور کینڈیڈیٹ پروفائل

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: پبلک اور اوورلی نیٹ کی v4/v6 متوازی چینلز بائنڈ کرنا، اور STUN ریفلیکشن مکمل کرنا۔
- `SharedBootPool`: ڈیمون کے STUN میپنگ، لوکل نیٹ کارڈ ویو اور لسننگ پورٹس کو کیش کرتا ہے؛ `fetch_refresh` / `apply_refresh` لاک فری بیک گراؤنڈ انکریمنٹل رفرش کی حمایت کرتا ہے۔
- گیٹوے پورٹ میپنگ: اسٹارٹ پر ڈیفالٹ گیٹوے کا پروب، RFC 6886 NAT-PMP / RFC 6887 PCP کے ذریعے UDP/TCP لیز حاصل کرنا، بیک گراؤنڈ میں لیوز پیریڈ پر ری نیو اور ڈیسٹرکشن پر ریلیز۔ ہر درخواست مختصر ٹائمن آؤٹ کے ساتھ، گیٹوے نہ ہونے یا CI ماحول میں بوٹسٹریپنگ میں رکاوٹ نہیں آتی۔

### کنکشن اسٹبلشمنٹ، ری یوز اور روئمنگ

- `boot_client_p2p` / `boot_server_p2p`: سنگل سیشن پی ٹو پی ڈبل اسٹیک کنکشن اسٹبلشمنٹ اور بیک گراؤنڈ پंचنگ ہیٹ ریونج۔
- `boot_mux_client` / `mux_daemon_spray`: مشترک ڈیمون پورٹ پر ملٹی سیشن امبسکریٹڈ کنکشن اسٹبلشمنٹ، سیمیٹرک NAT کوآرڈینیٹڈ اسپرے اور TCP سمٹائمیڈ اوپن (`obfs_tcp_sim_open`)۔
- `roam_obfs_udp`: نیٹوِکرک سوئچ کے بعد نئے UDP پورٹ سے پروب کر کے موجودہ ملٹی پیٹھ سیشن کو منتقل کرنا۔
