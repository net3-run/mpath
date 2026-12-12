# تنسيق النفاذ عبر NAT مستقل عن وقت التشغيل

`mpath-punch` تتولّى فتح مساريْن خلف NAT: تبادل نوع NAT والعناوين المرشحة بين الطرفين، اختيار استراتيجية الاتصال المباشر أو المخروطي أو المتماثل أو إعادة التوجيه، وتسليم مسار جاهز للاستخدام في الجلسة بعد نجاح الاستكشاف؛ ويمكن عند عدم توفّر UDP استخدام TCP الافتتاح المتزامن بدلاً منه.

لا يتعامل الـ crate نفسه مع الـ socket أو الساعة، بل كل I/O عبر `PunchHost`، وكل إشارة تُحقَن عبر `PunchSignal`، لذا يمكن تشغيل نفس الاستراتيجيات على وقت التشغيل الفعلي `hio` في [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) أو على المحاكي الحتمي [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## الاستخدام والواجهات

```rust
//! يُظهر كيفية اختيار استراتيجية النفاذ حسب نوع NAT لدى الطرفين، مع التحقق من رسائل استكشاف النفاذ.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // يستخدم NAT المخروطي مقابل NAT المتماثل القابل للتنبؤ تنبؤ المنفذ على الجانب المتماثل
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // حزمة الاستكشاف ثابتة 32 بايت، مع magic وفحص CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // يردّ الطرف المقابل بـ Pong مستخدماً nonce الخاص به
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

الكود الكامل في [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### اختيار الاستراتيجية

`select_punch_method(local, remote)` تُجمّع نوعي `NatType` لدى الطرفين إلى `UdpNatClass` (`Open`، `Cone`، `EasySym`، `HardSym`، `Unknown`)، ثم تستعلم عن جدول القرارات للحصول على `PunchMethod`:

- `Direct`: كلا الطرفين على الشبكة العامة، اتصال مباشر.
- `Cone`: أحد الطرفين مفتوح أو كلاهما مخروطي.
- `SymToCone`: تركيبة مخروطي ومتماثل.
- `BothEasySym`: كلاهما NAT متماثل بخطوة قابلة للتنبؤ.
- `TcpSimOpen`: يختاره المُطلِق نفسه عند عدم توفّر مسار UDP باستخدام `TcpPuncher`، ولا تُرجعه جدول القرارات.
- `RelayOnly`: أحد الطرفين مجهول أو متماثل صلب، لا خيار سوى إعادة التوجيه。

### `PunchProfile` والعناوين المرشحة

يحمل `PunchProfile` حقل `nat`، خطوة التنبؤ `stride`، `nonce` لحسم التعارض، وحتى `MAX_CANDIDATE_CNT` من `Candidate`. يتكوّن `Candidate` من `LinkAddr` والأولوية وما إذا كان عنواناً انعكاسياً. ينفّذ `Encode` / `Decode` ويمكن وضعه مباشرة في حمولة رسالة التحكم.

### `PunchPacket`

حزمة استكشاف ثابتة 32 بايت، بعد magic والإصدار تليها بالترتيب `kind` (`Ping` / `Pong`)، `flag`، `session_token`، `sender_nonce`، `seq`، وآخر 4 بايتات هي CRC32.

- `ping(session_token, sender_nonce, seq)` تولّد الاستكشاف.
- `pong(local_nonce)` تولّد الرد.
- `encode_to(buf)` تكتب وتعيد الطول.
- `decode_verify(pkt)` تتحقق من الطول وmagic والإصدار وCRC32.

### `PunchCoordinator`

سير عمل النفاذ الكامل:

- `negotiate(signal, local, req_id)` تتبادل `PunchProfile`، وتحدّد `GlareRole` حسب قيمة `nonce`، وتعيد الملف الشخصي البعيد والاستراتيجية المختارة والدور.
- `run_strategy(peer_key, role, ctx, strategy)` تنفّذ الاستراتيجية تحت حماية التراجع والقائمة السوداء وقفل الحصرية للنفاذ المتماثل، وتعيد `Vec<PunchedPath>`.

`resolve_glare` هو حسم حتمي للافتتاح المتزامن. `PunchBackoff` تتراجع أُسية حسب عدد مرات الفشل، `PunchBlacklist` تُغلق الطرف المقابل مؤقتاً بعد فشل متكرر، `SymPunchLock` تضمن تشغيل نفاذ متماثل ثقيل واحد فقط في أي لحظة.

### الاستراتيجيات المدمجة

- `ConePuncher`: بعد تبادل العناوين المرشحة تُرسل استكشافات ثنائية الاتجاه، مناسبة لـ NAT المخروطي.
- `SymPuncher`: `sym_to_cone()` للمخروطي مقابل المتماثل، `both_easy_sym()` للطرفين المتماثلين القابلين للتنبؤ؛ داخلياً تستخدم `PortSpray` للرشّ حول المنفذ المتوقع.
- `TcpPuncher`: تعيد استخدام نفس المنفذ المحلي لفتح TCP المتزامن والتحقق من الاتصال.

تُنفّذ جميعها `PunchStrategy`، وتوفّر `method` و`signal_range` و`initiate` و`respond`، وتستدعيها `PunchCoordinator`.

### `PunchHost` و`PunchSignal`

`PunchHost` تجريد لـ I/O والساعة: تخصيص/استعادة المخازن المؤقتة، ربط UDP، ربط حوض المنافذ، فتح TCP المتزامن، النوم، الوقت الحالي، العناوين الانعكاسية وإعداد TTL. التنفيذ الفعلي في `HioPunchHost` و`ObfsPunchHost` من `mpath-hio`، والتنفيذ المحاكي في `SimPunchHost`.

`PunchSignal` تشترط فقط الإرسال والاستقبال لـ `ControlMsg`. يمكن لـ `CtlPunchSignal` تكيّف أي `mpath_ctl::ControlChannel` كقناة إشارة.

### الـ crate ذات الصلة

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): أنواع NAT والخطوة.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): رسائل التحكم وقنوات الإشارة.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): تجريد المسار والعنوان.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：مضيف socket حقيقي.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：مضيف حتمي ومحاكاة NAT.
