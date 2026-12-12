# روابط حزم بلا وقت تشغيل

يحدّد لطبقة النقل نموذج روابط منفصل عن تطبيقات المقابس: يصف `LinkAddr` / `LinkMeta` العنوان وMTU والقدرات، ويصف `AsyncLink` / `OwnedBuf` الإرسال والاستقبال غير المتزامن القائم على إعادة الملكية.

يختار محرك المسارات المتعددة الروابط وفق `LinkAddr`، ويحدّد المعالجة الدفعية وGSO وECN واستكشاف MTU وفق `LinkCaps`، دون الحاجة لمعرفة ما إذا كانت الطبقة التحتية UDP أو TCP أو وسيطًا أو حلقة داخلية للذاكرة.

يُنفَّذ تنسيق الخط بواسطة [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)؛ ويمكن ربط المشغِّل غير المتزامن بـ [hio](https://atomgit.com/net3/hio).

## الاستخدام والواجهات

```rust
//! يوضّح إنشاء `LinkAddr` و`LinkMeta` وترميزهما وفكّ ترميزهما ذهابًا وإيابًا.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // بعد الترميز، يُفكَّك الترميز من المخزن المؤقت نفسه، ويجب استعادة العنوان بالكامل
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // عند ربط الرابط، تُملأ المعلومات الوصفية الثابتة مرة واحدة
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` و`LinkMeta`

يستخدم `LinkAddr` تخطيطًا موحدًا لتمثيل عناوين الروابط المختلفة: `kind` و`port_hint` و16 بايت لـ`ip` (يُخزَّن IPv4 على هيئة `::ffff:a.b.c.d`) و`scope_id`، مع ترميز ثابت الطول بحجم `ADDR_WIRE_LEN` بايت.

تنشئ `unspec(kind)` عنوانًا نائبًا؛ وتنشئ `loopback_v4(port)` عنوان حلقة IPv4 على `127.0.0.1` للاختبار والمعايير المرجعية للحلقة؛ وتنشئ `from_socket_addr` / `from_tcp_addr` عنوانًا من `SocketAddr`؛ ولا تُرجع `to_socket_addr` نتيجة إلّا لعناوين UDP/TCP؛ وتتحقّق `is_v4_mapped` من بادئة IPv4 المُجسَّمة.

تتحقّق `is_public_ipv4` / `is_public_ipv6` / `is_public_ip` من قابلية العنوان للتوجيه عالميًا، مع استبعاد الشبكات الخاصة وCGNAT وFake-IP والحلقة والعناوين المحلية للوصلة وعناوين التوثيق؛ وتعيد `mpath-pubip` و`mpath-doh` استخدام هذه المجموعة من التحقّقات.

`LinkMeta` وصف لا يتغير بعد الربط: رقم الرابط `id`، والنوع `kind`، والقدرات `caps`، والحد الأقصى لحجم الحزمة `mtu`، والحد الأقصى لعدد أجزاء GSO `gso_max_seg`، والعنوان المحلي `local`.

### ترميز وفكّ ترميز IP اختياري

تستخدم `encode_opt_ip(ip, w)` / `decode_opt_ip(r)` علامة عائلة بحجم بايت واحد (`0` / `4` / `6`) مع عنوان بحجم 4/16 بايت لترميز نقاط نهاية IPv4/IPv6 اختيارية، وذلك لإعادة استخدامها في رسائل مستوى التحكم الخاصة بـ`bbb` و`msync`.

### `LinkKind` و`LinkCaps`

يغطي `LinkKind` الأنواع `UdpV4` / `UdpV6` / `UdpDual` و`TcpV4` / `TcpV6` / `TcpDual` و`Relay` و`Overlay` و`InMemory` و`Custom`؛ وتُستخدم `is_udp` / `is_tcp` / `is_socket` للتفرّع.

`LinkCaps` حقل قدرات من نوع `u16`:

- `BATCH_SEND` / `BATCH_RECV`: الإرسال والاستقبال الدفعيان.
- `GSO` / `GRO`: إلغاء تحميل تجزئة الإرسال وتجميع الاستقبال.
- `ECN`: إمكانية قراءة وكتابة علامات ECN.
- `IPV6`: رابط IPv6.
- `LOCAL_ONLY`: متاح محليًا فقط.
- `RELIABLE_STREAM`: ناقل تدفق موثوق ومرتب، يتخطى إعادة الإرسال على مستوى الحزمة والتحكم بالازدحام.
- `MULTIPLEX_RELAY`: تنسيق إطارات متعدد الإرسال عبر وسيط.
- `MAY_FRAGMENT`: لا يمكن ضمان عدم التجزئة، لذا يُتخطى استكشاف MTU صاعدًا.

### `RxMeta`

معلومات وصفية عند اكتمال الاستقبال: `len` عدد البايتات الفعّالة، و`src` عنوان الطرف الآخر، و`gso_seg` عدد أجزاء التجميع، و`ecn` بتات ECN، و`head` إزاحة بداية النص الصريح، و`buf_idx` فهرس الخانة. تنشئ `plain` القيمة الافتراضية دون معلومات إلغاء تحميل.

### `AsyncLink` و`OwnedBuf`

`OwnedBuf` تجريد ملكية لمخزن مؤقّت مجمّع: يوفر `as_slice` / `as_mut_slice` و`clear` و`copy_from` و`try_copy_from` (يُرجع `false` عند عدم كفاية السعة) و`truncate` و`capacity`، بالإضافة إلى `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` الاختيارية. وقد نفّذت `Vec<u8>` هذه السمة بالفعل.

`AsyncLink<B: OwnedBuf>` غير مرتبط بوقت التشغيل، ولا تتضمن الـ future المُرجَعة قيد `Send`:

- `meta`: تُرجع `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: بعد الإرسال أو الاستقبال يُعاد المخزن المؤقت، وتُرجع `(النتيجة, buf)`.
- `recv_meta_from(buf)`: تُرجع مع `RxMeta`؛ أما `recv_meta_bytes` فتستقبل مباشرةً في `BytesMut`، وتُرجع `Unsupported` للأنظمة الخلفية غير الداعمة.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: مسارات سريعة غير حاجزة، و`None` تعني `WouldBlock` أو عدم الدعم.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: حجز رأسية، وتغليف المخزن المؤقت المُعدّ مسبقًا في مكانه، وإرساله.
