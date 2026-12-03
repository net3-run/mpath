# ثقب ثنائي المكدس وتمهيد متعدد المسارات

يستخرج `mpath-boot` عملية إنشاء اتصال تطبيقات المسارات المتعددة إلى طبقة تمهيد مستقلة: انعكاس STUN، وثقب متزامن عبر أربع قنوات للشبكة العامة وشبكة التغطية/الشبكة الداخلية، وسباق UDP، والفتح المتزامن لـ TCP، والتجوال عند انقطاع الشبكة وتغيير المنفذ، لتكون مشتركة بين [msync](https://atomgit.com/net3/mpath/tree/main/msync) و[bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

تستخدم الطبقة السفلى [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)، و[mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)، و[mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) و[mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

يطبّق العميل تراجعًا متزامنًا وفق RFC 8305: بعد بدء ثقب UDP بـ 200 ms، يتصل بجميع مرشحات TCP في الوقت نفسه، ويفوز أول من ينجح؛ وعند حظر UDP لا ينتظر اكتمال نافذة الثقب كاملة. يفحص ملف المرشحات واجهات الجهاز المحلي أولًا، وعند غياب IPv6 عام أو ULA يُتخطّى STUN v6.

## الاستخدام والواجهات

```rust
//! يعرض إنشاء عرض منفذ مشترك، وملف مرشحات ثنائي المكدس، وحاملات نصية صريحة/مموّهة.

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
    // تجميع منافذ UDP المشتركة ذات المسارات الأربعة ومنافذ TCP للاستماع
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // إنشاء ملف مرشحي الثقب وفق IP المرئي للنظير، واستخراج قائمتي عناوين UDP/TCP.
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // حاملات صريحة أو مموّهة بإعداد صفري للاختيار منها عند إنشاء الاتصال لاحقًا.
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### حاملات النقل

- `PlainCarrier`: يستخدم نقل UDP/TCP الصريح الخاص بـ `HioLink` مباشرةً.
- `ObfsCarrier`: يطبّق `ObfsLink` على كل مسار فرعي UDP/TCP، ليلائم إزالة تعدد الإرسال للمنفذ المشترك.
- `AeadCarrier`: حاملة AES-256-GCM اتجاهية؛ يُوسَّع جدولا مفاتيح مرة واحدة فقط، ويُشاركان عبر `Rc` إلى جميع مآخذ ثقب الثقوب.

### مجمّع المنافذ وملف المرشحات

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: يربط قنوات v4/v6 المتزامنة للشبكة العامة وشبكة التغطية، ويكمل انعكاس STUN.
- `SharedBootPool`: يخزّن مؤقتًا تعيينات STUN لعملية الخدمة (daemon)، وعرض بطاقات الشبكة المحلية، ومنافذ الاستماع؛ ويدعم `fetch_refresh` / `apply_refresh` تحديثًا تزايديًا خلفيًا خاليًا من الأقفال.
- تعيين منفذ البوابة: يكتشف البوابة الافتراضية فور البدء، ويطلب تأجيرات UDP/TCP وفق RFC 6886 NAT-PMP / RFC 6887 PCP، ويجددها في الخلفية وفق مدة التأجير ويحررها عند التفكيك. يُرفَق بكل طلب مهلة قصيرة؛ ولن تؤدي بيئة بلا بوابة أو بيئة CI إلى إعاقة التمهيد.

### إنشاء الاتصال وإعادة الاستخدام والتجوال

- `boot_client_p2p` / `boot_server_p2p`: إنشاء اتصال نقطة-إلى-نقطة ثنائي المكدس لجلسة واحدة، والتجميع الساخن لثقوب الخلفية.
- `boot_mux_client` / `mux_daemon_spray`: إنشاء اتصال متعدد الجلسات مموّه على منفذ خدمة مشترك، ونثر تعاوني عبر NAT متماثل، وفتح TCP متزامن (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: بعد تبديل الشبكة، يستكشف بمنفذ UDP جديد الجلسات القائمة متعددة المسارات ويرحّلها.
