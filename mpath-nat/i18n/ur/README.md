# NAT طرزِ عمل کی درجہ بندی اور STUN انکوڈنگ/ڈیکوڈنگ

`mpath-nat` ایک بغیر I/O والی NAT تشخیصی لائبریری ہے: یہ STUN کھوج سے حاصل شدہ میپ شدہ پتوں کو NAT طرزِ عمل کی 9 اقسام میں مرتب کرتی ہے، اور پورٹ آف سیٹ کی بنیاد پر یہ طے کرتی ہے کہ سیمیٹرک NAT کا آف سیٹ قابلِ پیش گوئی ہے یا نہیں، اور براہِ راست پورٹ مپنگ کیا جا سکتا ہے یا نہیں۔

یہی crate RFC 5389 STUN بائنڈنگ پیغامات کی انکوڈنگ/ڈیکوڈنگ، NAT-PMP اور PCP پورٹ مپنگ پیغامات کی پارسنگ، نیز متوازی کھوجوں کے لیے دوبارہ استعمال ہونے والے EWMA اور ہج ڈیلی کیلکولیشن کی سہولت بھی فراہم کرتا ہے۔

## استعمال اور انٹرفیس

```rust
//! STUN بائنڈنگ پیغامات کی انکوڈنگ/ڈیکوڈنگ اور NAT طرزِ عمل کی درجہ بندی کا مظاہرہ۔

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

  // درخواست کو انکوڈ کرکے واپس پڑھیں، اور FINGERPRINT اور فیلڈز کی مطابقت کی تصدیق کریں
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // میپ شدہ پتا رکھنے والا جواب تیار کریں اور اسے ڈیکوڈ کریں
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

  // مشاہدات کی بنیاد پر NAT طرزِ عمل کا تعین کریں: میپ شدہ پتا تبدیل نہیں ہوا اور نہ ہی IP/پورٹ بدلنے کا جواب ملا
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

مکمل کوڈ یہاں دیکھیں: [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)۔

### `NatType`

9 اقدار پر مشتمل ایک enum، جو RFC 5780 اور قابلِ پیش گوئی قدم والے سیمیٹرک NAT سے مطابقت رکھتا ہے:

- `OpenInternet`: مقامی عوامی پتا اور میپ شدہ پتا ایک جیسے ہیں۔
- `NoPat`: عوامی IP موجود ہے، لیکن پورٹ کو 1:1 انداز میں تبدیل کیا گیا ہے۔
- `FullCone`، `Restricted`، `PortRestricted`: ایپلائنٹ سے آزاد مخروطی NAT، جن کا فرق انٹری فِلٹرنگ کی شرائط میں ہے۔
- `Symmetric`: میپ شدہ پورٹ مقصد کے پتے کے ساتھ بدلتی ہے، اور آف سیٹ قابلِ پیش گوئی نہیں۔
- `SymUdpFirewall`: صرف ان مقاصد کو اجازت دیتا ہے جن کے لیے پہلے ہی آؤٹ باؤنڈ ریکارڈ موجود ہو؛ میپ شدہ پتا خود مقصد کے ساتھ نہیں بدلتا۔
- `SymmetricEasyInc`، `SymmetricEasyDec`: پورٹ ایک مقررہ مثبت/منفی قدم کے مطابق بڑھتی/گھٹتی ہے، اس لیے قابلِ پیش گوئی اور پورٹ اسپرے کے لیے موزوں۔

تعیین میں معاون فنکشنز: `is_open`، `is_cone`، `is_easy_sym`، `is_symmetric`۔ سیرلائزیشن کے لیے `as_u8` / `from_u8`، اور `Encode` / `Decode` کا نفاذ۔

### `NatClassifier`

`NatProbeInput` ایک کھوج کے تمام خام مشاہدات وصول کرتا ہے:

- `local_addr`: مقامی بائنڈنگ پتا۔
- `mapped_primary`: مرکزی STUN ایپلائنٹ کی جانب سے رپورٹ کیا گیا بیرونی پتا۔
- `mapped_other`: اسی مقامی socket سے دوسرے STUN ایپلائنٹ کو درخواست دینے پر حاصل ہونے والا میپ شدہ پتا۔
- `mapped_stun_li`: پوچھ گچھ کے ترتیب کے مطابق ریکارڈ کیے گئے متعدد آزاد STUN میپ شدہ پتے۔
- `recv_change_ip_port`، `recv_change_port`: آیا RFC 5780 کے تحت IP بدلنے/پورٹ بدلنے والے جوابات وصول ہوئے۔
- `port_sample_li`: متعدد تسلسلی بائنڈنگز سے حاصل ہونے والے میپ شدہ پورٹس، جن سے قدم کا اندازہ لگایا جاتا ہے۔

`NatClassifier::classify(&input)`، `NatReport { nat, mapped, stride }` واپس کرتا ہے۔ `stride` پورٹ کے قدم کا تخمینہ ہے؛ اگر اندازہ ممکن نہ ہو تو یہ 0 ہوتا ہے۔

### STUN پیغامات

`StunReq`، Binding Request کو ظاہر کرتا ہے؛ اس کے فیلڈز 12 بائٹ کا `tx_id`، `change_ip`، `change_port` اور `add_fingerprint` ہیں۔ `encode_to(&mut buf)` پیغام میں لکھتا ہے اور لمبائی واپس کرتا ہے، جبکہ `decode_from(pkt)` magic cookie اور FINGERPRINT کی تصدیق کرتا ہے۔ `StunResp`، `mapped` اور `other` کے دو اختیاری ایپلائنٹس رکھتا ہے، اور اس کے انکوڈنگ/ڈیکوڈنگ انٹرفیس بھی یکساں ہیں۔

### پورٹ مپنگ

- `MapRequest` + `MapProtocol`: `encode_natpmp`، NAT-PMP درخواست تیار کرتا ہے، جبکہ `encode_pcp`، PCP درخواست تیار کرتا ہے۔
- `decode_natpmp_map` / `decode_pcp_map`: جوابات کو پارس کرکے `MapLease` یا `PcpMapResponse` حاصل کرتے ہیں۔
- `renew_after_sec`: لیص کی مدت کے مطابق تجدید کا وقت واپس کرتا ہے۔

### تاخیر کا تخمینہ

`EwmaRtt`، `record_ok(rtt_us)` کے ذریعے کامیاب نمونوں کو ضم کرتا ہے (alpha قدر 1/4 ہے)، `record_fail(now_ns)` کے ذریعے اُسّی گھٹاؤ کے ساتھ کول ڈاؤن میں داخل ہوتا ہے، اور `in_cooldown` معلوم کرتا ہے کہ آیا اب بھی کول ڈاؤن جاری ہے۔

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)`، RTT کی p75 قدر کو 1.5 سے ضرب دے کر مقررہ حد کے اندر رکھتا ہے، اور اسے متوازی درخواستوں کے لیے ہج ڈیلی کے طور پر استعمال کرتا ہے؛ کوئی نمونہ موجود نہ ہو تو `fallback` واپس کرتا ہے۔

### متعلقہ crates

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): بائنری ریڈ/رائٹ اور `Encode` / `Decode`۔
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): درجہ بندی کے نتائج استعمال کرکے پورٹ مپنگ کی حکمتِ عملی منتخب کرتا ہے۔
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): NAT گیٹ وے کی 9 حالتوں کی نقل کرتا ہے۔
