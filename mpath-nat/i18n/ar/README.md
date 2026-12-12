# تصنيف سلوكيات NAT وترميز/فك ترميز STUN

`mpath-nat` هي مكتبة لتحديد نوع NAT لا تتضمن أي عمليات إدخال/إخراج: تجمع عناوين التعيين التي تم الحصول عليها من اختبارات STUN في 9 أنواع من سلوكيات NAT، وتحدد ما إذا كان يمكن التنبؤ بـ NAT المتماثل بناءً على إزاحة المنفذ، وما إذا كان يمكن اختراقه مباشرةً.

توفر الحزمة نفسها أيضًا ترميز/فك ترميز رسائل ارتباط STUN وفقًا لـ RFC 5389، وتحليل رسائل تعيين المنافذ الخاصة بـ NAT-PMP و PCP، بالإضافة إلى EWMA وحساب تأخير التحوط لإعادة استخدام الاختبارات المتزامنة.

## الاستخدام والواجهة

```rust
//! عرض توضيحي لترميز/فك ترميز رسائل ارتباط STUN وتصنيف سلوكيات NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // ترميز الطلب وإعادة قراءته للتحقق من تطابق FINGERPRINT والحقول
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // إنشاء استجابة تحتوي على عنوان التعيين وفك ترميزها
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // تحديد سلوك NAT بناءً على النتائج المرصودة: ظل عنوان التعيين ثابتًا ولم يتم استلام أي استجابة بتغيير IP/المنفذ
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

للاطلاع على الكود الكامل، راجع [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

تعداد من 9 قيم، يتوافق مع RFC 5780 ومع NAT المتماثل ذي الخطوة القابلة للتنبؤ:

- `OpenInternet`: يتطابق عنوان IP العام المحلي مع عنوان التعيين.
- `NoPat`: عنوان IP عام، لكن المنفذ يُعاد كتابته بنسبة 1:1.
- `FullCone` و `Restricted` و `PortRestricted`: أنواع NAT مخروطية لا تعتمد على نقطة النهاية، ويكمن الاختلاف بينها في شروط تصفية الاتصالات الواردة.
- `Symmetric`: يتغير منفذ التعيين وفقًا لعنوان الوجهة، ولا يمكن التنبؤ بالإزاحة.
- `SymUdpFirewall`: يسمح فقط بالوجهات التي يوجد لها سجل صادر مسبق، ولا يتغير عنوان التعيين نفسه مع تغير الوجهة.
- `SymmetricEasyInc` و `SymmetricEasyDec`: يزداد المنفذ أو ينقص بخطوة ثابتة موجبة/سالبة، مما يجعله قابلاً للتنبؤ ومناسبًا لرش المنافذ.

دوال مساعدة للتحديد: `is_open` و `is_cone` و `is_easy_sym` و `is_symmetric`. للتسلسل، تُستخدم `as_u8` / `from_u8`، مع تطبيق `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` يستقبل جميع الملاحظات الأولية من اختبار واحد:

- `local_addr`: عنوان الارتباط المحلي.
- `mapped_primary`: العنوان الخارجي الذي أبلغت عنه نقطة STUN الرئيسية.
- `mapped_other`: عنوان التعيين الذي تم الحصول عليه من نقطة STUN ثانية لنفس المقبس المحلي.
- `mapped_stun_li`: قائمة بعناوين التعيين المستقلة من STUN، مسجلة حسب ترتيب الاستعلام.
- `recv_change_ip_port` و `recv_change_port`: تشير إلى ما إذا كانت حزم الرد الخاصة بتغيير IP/تغيير المنفذ وفقًا لـ RFC 5780 قد وصلت.
- `port_sample_li`: منافذ الربط التي تم الحصول عليها من عمليات ربط متسلسلة متعددة، وتُستخدم لاستنتاج حجم الخطوة.

`NatClassifier::classify(&input)` تُرجع `NatReport { nat, mapped, stride }`. يمثّل `stride` حجم الخطوة المستنتج للمنافذ، وتكون قيمته 0 إذا تعذّر الاستنتاج.

### رسائل STUN

`StunReq` يمثّل طلب الربط (Binding Request)، وتتضمن حقوله 12 بايت من `tx_id` و`change_ip` و`change_port` و`add_fingerprint`. تكتب `encode_to(&mut buf)` الرسالة وتُرجع طولها، بينما تتحقق `decode_from(pkt)` من magic cookie و`FINGERPRINT`. يحمل `StunResp` نقطتي نهاية اختياريتين هما `mapped` و`other`، وتُستخدم نفس واجهات الترميز وفك الترميز.

### ربط المنافذ

- `MapRequest` + `MapProtocol`: تُنشئ `encode_natpmp` طلب NAT-PMP، بينما تُنشئ `encode_pcp` طلب PCP.
- `decode_natpmp_map` / `decode_pcp_map`: تحلل الاستجابة للحصول على `MapLease` أو `PcpMapResponse`.
- `renew_after_sec`: تحدّد وقت التجديد بناءً على مدة الاستئجار.

### تقدير التأخير

`EwmaRtt` تستخدم `record_ok(rtt_us)` لدمج العينات الناجحة (بمعامل alpha قدره 1/4)، وتستخدم `record_fail(now_ns)` للتراجع الأسي والدخول في فترة تهدئة، بينما تتحقق `in_cooldown` مما إذا كان النظام لا يزال في فترة التهدئة.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` تأخذ المئين 75 (p75) من RTT وتضربه في 1.5، ثم تحصره ضمن النطاق المحدد لاستخدامه كتأخير تعويضي للطلبات المتزامنة؛ وإذا لم تتوفر أي عينات، تُرجع `fallback`.

### وحدات crate ذات صلة

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): للقراءة والكتابة الثنائية، مع `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): تختار استراتيجية اختراق الجدار الناري بناءً على نتائج التصنيف.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): يحاكي بوابة NAT ذات 9 حالات.
