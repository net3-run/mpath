# NAT پورٹ ہولنگ کی وقتِ اجرا سے آزاد ہم آہنگی

`mpath-punch` NAT کے بعد دونوں راستوں کو فعال کرنے کا ذمہ دار ہے: دونوں فریقوں کے NAT اقسام اور امیدوار پتوں کا تبادلہ کرتا ہے، براہِ راست، مخروطی، متناسب یا ریلی اسٹریٹیجی منتخب کرتا ہے، اور جانچ کامیاب ہونے کے بعد ایسی لنک فراہم کرتا ہے جسے سیشن کو براہِ راست دیا جا سکتا ہے؛ UDP دستیاب نہ ہو تو TCP بیک وقت کھولنے کا متبادل استعمال کیا جا سکتا ہے۔

خود crate socket یا گھڑی سے براہِ راست رابطہ نہیں کرتا؛ تمام I/O `PunchHost` کے ذریعے اور تمام سگنلنگ `PunchSignal` کے ذریعے داخل کی جاتی ہے، اسی لیے وہی اسٹریٹیجی حقیقی `hio` وقتِ اجرا پر [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) میں چل سکتی ہے اور تعیّناتی سیمیولیٹر [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) میں بھی۔

## استعمال اور انٹرفیس

```rust
//! دونوں فریقوں کے NAT اقسام کے مطابق پورٹ ہولنگ اسٹریٹیجی منتخب کرنے اور پورٹ ہولنگ کے جانچی پیغامات کی تصدیق کرنے کی نمائش۔

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // مخروطی NAT پیش گوئی پذیر متناسب NAT کے لیے متناسب جانب کے پورٹ کی پیش گوئی استعمال کرتا ہے
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // جانچی پیکیج کا حجم مقررہ 32 بائٹس ہے، magic اور CRC32 تصدیق کے ساتھ
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // سامنے والا فریق اپنے nonce کے ساتھ Pong کا جواب دیتا ہے
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

مکمل کوڈ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) میں دیکھیں۔

### اسٹریٹیجی کا انتخاب

`select_punch_method(local, remote)` دونوں فریقوں کے `NatType` کو `UdpNatClass` (`Open`، `Cone`، `EasySym`، `HardSym`، `Unknown`) میں جمع کرتا ہے، پھر فیصلہ میز سے `PunchMethod` حاصل کرتا ہے:

- `Direct`: دونوں فریق عوامی نیٹ ورک پر ہیں، براہِ راست رابطہ۔
- `Cone`: کسی ایک جانب کھلا NAT ہو یا دونوں جانب مخروطی NAT ہوں۔
- `SymToCone`: مخروطی اور متناسب NAT کا امتزاج۔
- `BothEasySym`: دونوں جانب پیش گوئی پذیر قدم والے متناسب NAT ہوں۔
- `TcpSimOpen`: UDP راستہ دستیاب نہ ہو تو کال کرنے والا الگ سے `TcpPuncher` منتخب کرتا ہے؛ فیصلہ میز اسے واپس نہیں کرتی۔
- `RelayOnly`: کسی ایک جانب NAT نامعلوم یا سخت متناسب ہو، تو صرف ریلی کے ذریعے رابطہ ممکن ہے۔

### `PunchProfile` اور امیدوار پتے

`PunchProfile` میں `nat`، پیش گوئی کے قدم `stride`، تصادم کے فیصلے کے لیے `nonce`، اور زیادہ سے زیادہ `MAX_CANDIDATE_CNT` عدد `Candidate` شامل ہوتے ہیں۔ ہر `Candidate` میں `LinkAddr`، ترجیح اور یہ کہ آیا پتا ریفلیکٹڈ ہے، شامل ہوتا ہے۔ `Encode` / `Decode` نافذ کرتا ہے اور براہِ راست کنٹرول پیغام کے payload میں رکھا جا سکتا ہے۔

### `PunchPacket`

جانچی پیکیج کا حجم مقررہ 32 بائٹس ہے؛ magic اور ورژن کے بعد بالترتیب `kind` (`Ping` / `Pong`)، `flag`، `session_token`، `sender_nonce`، `seq` آتے ہیں، جبکہ آخری 4 بائٹس CRC32 کے لیے ہیں۔

- `ping(session_token, sender_nonce, seq)` جانچی پیکیج تیار کرتا ہے۔
- `pong(local_nonce)` جوابی پیکیج تیار کرتا ہے۔
- `encode_to(buf)` ڈیٹا کو buf میں لکھتا ہے اور لمبائی واپس کرتا ہے۔
- `decode_verify(pkt)` لمبائی، magic، ورژن اور CRC32 کی تصدیق کرتا ہے۔

### `PunchCoordinator`

پورٹ ہولنگ کی ایک ہم آہنگی کا مکمل عمل:

- `negotiate(signal, local, req_id)`، `PunchProfile` کا تبادلہ کرتا ہے، `nonce` کی قدر کے مطابق `GlareRole` طے کرتا ہے، اور دور دراز فریق کا profile، منتخب کردہ طریقہ اور کردار واپس کرتا ہے۔
- `run_strategy(peer_key, role, ctx, strategy)`، ریٹریٹ، بلیک لسٹ اور متناسب پورٹ ہولنگ کے باہمی قفل کے تحفظ کے تحت اسٹریٹیجی چلاتا ہے اور `Vec<PunchedPath>` واپس کرتا ہے۔

`resolve_glare` تعیّناتی طور پر دونوں جانب سے هم وقت فیصلہ طلبی کا فیصلہ کرتا ہے۔ `PunchBackoff` ناکامیوں کی تعداد کے مطابق اسی ترقیاتی وقفہ بڑھاتا ہے، `PunchBlacklist` مسلسل ناکامیوں کے بعد سامنے والے فریق کو عارضی طور پر بلاک کرتا ہے، اور `SymPunchLock` یقینی بناتا ہے کہ ایک وقت میں صرف ایک بھاری متناسب پورٹ ہولنگ چلے۔

### اندرونی اسٹریٹیجیز

- `ConePuncher`: امیدوار پتوں کے تبادلے کے بعد دونوں جانب جانچی پیکیج بھیجتا ہے؛ مخروطی NAT کے لیے موزوں۔
- `SymPuncher`: `sym_to_cone()` مخروطی سے متناسب NAT کے لیے اور `both_easy_sym()` دونوں جانب پیش گوئی پذیر متناسب NAT کے لیے؛ اندرونی طور پر `PortSpray` پیش گوئی کردہ پورٹ کے آس پاس پورٹس آزمانے کے لیے استعمال کرتا ہے۔
- `TcpPuncher`: ایک ہی مقامی پورٹ دوبارہ استعمال کرکے TCP بیک وقت کھولتا اور کنکشن کی تصدیق کرتا ہے۔

یہ سب `PunchStrategy` نافذ کرتے ہیں اور `method`، `signal_range`، `initiate` اور `respond` فراہم کرتے ہیں؛ انہیں `PunchCoordinator` کال کرتا ہے۔

### `PunchHost` اور `PunchSignal`

`PunchHost`، I/O اور گھڑی کو ابسٹریکٹ کرتا ہے: بفر مختص/واپس لینا، UDP بائنڈ کرنا، پورٹ پول بائنڈ کرنا، TCP بیک وقت کھولنا، سونا، موجودہ وقت، ریفلیکٹڈ پتہ اور TTL سیٹ کرنا۔ حقیقی نفاذ `mpath-hio` کے `HioPunchHost` اور `ObfsPunchHost` میں، جبکہ سیمیولیٹڈ نفاذ `SimPunchHost` میں موجود ہے۔

`PunchSignal` سے صرف `ControlMsg` بھیجنے اور وصول کرنے کی توقع کی جاتی ہے۔ `CtlPunchSignal` کسی بھی `mpath_ctl::ControlChannel` کو سگنلنگ چینل میں ڈھال سکتا ہے۔

### متعلقہ crates

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT کی اقسام اور قدم۔
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): کنٹرول پیغامات اور سگنلنگ چینلز۔
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): لنک اور پتوں کی ابسٹریکشن۔
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：حقیقی سوکیٹ ہوسٹ۔
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：قطعی ہوسٹ اور NAT کی نقل۔
