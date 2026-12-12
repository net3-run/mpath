# کوئی رن ٹائم ڈیٹا گرام لنک نہیں

ٹرانسپورٹ تہہ کے لیے سوکٹس امپلیメンٹیشن سے علیحدہ لنک ماڈل متعین کریں: `LinkAddr` / `LinkMeta` ایڈریس، MTU اور صلاحیتوں کی وضاحت کرتے ہیں، جبکہ `AsyncLink` / `OwnedBuf` ملکیت واپسی پر مبنی غیر متزامن ارسال و استقبال کی وضاحت کرتے ہیں۔

ملٹی پاتھ انجن `LinkAddr` کے مطابق لنک منتخب کرتا ہے اور `LinkCaps` کی بنیاد پر بیچ پروسیسنگ، GSO، ECN اور MTU ڈٹیکشن کا فیصلہ کرتا ہے؛ اسے یہ جاننے کی ضرورت نہیں کہ نچلی تہہ UDP، TCP، ریلی یا میموری لوپ بیک ہے۔

لائن فارمیٹ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) کے ذریعے نافذ کیا گیا ہے؛ غیر متزامن ڈرائیور کو [hio](https://atomgit.com/net3/hio) سے جوڑا جا سکتا ہے۔

## استعمال اور انٹرفیس

```rust
//! `LinkAddr` اور `LinkMeta` کی تشکیل، انکوڈنگ اور واپسی کی ڈیکوڈنگ کا مظاہرہ۔

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // انکوڈنگ کے بعد اسی بفر سے ڈیکوڈ کرنے پر ایڈریس مکمل طور پر بحال ہونا چاہیے
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // لنک بائنڈ کرتے وقت یکجا جامد میٹا معلومات درج کریں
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

### `LinkAddr` اور `LinkMeta`

`LinkAddr` مختلف اقسام کے لنک ایڈریسز کو یکساں ترتیب میں ظاہر کرتا ہے: `kind`، `port_hint`، 16 بائٹ `ip` (IPv4 کو `::ffff:a.b.c.d` کے طور پر محفوظ کیا جاتا ہے) اور `scope_id`؛ مستقل طول کی انکوڈنگ `ADDR_WIRE_LEN` بائٹس میں ہوتی ہے۔

`unspec(kind)` ایک پلیس ہولڈر ایڈریس بناتا ہے؛ `loopback_v4(port)` ٹیسٹنگ اور لوپ بیک بنچ مارک کے لیے `127.0.0.1` کا IPv4 لوپ بیک لنک ایڈریس تشکیل دیتا ہے؛ `from_socket_addr` / `from_tcp_addr` سے `SocketAddr` سے ایڈریس بنایا جاتا ہے؛ `to_socket_addr` صرف UDP/TCP ایڈریس کے لیے نتیجہ واپس کرتا ہے؛ `is_v4_mapped` IPv4 میپڈ پریفکس کی جانچ کرتا ہے۔

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` یہ جانچتے ہیں کہ آیا ایڈریس عالمی سطح پر روٹ ایبل ہے، اور نجی نیٹ سیکشنز، CGNAT، Fake-IP، لوپ بیک، لنک لوکل اور دستاویزی ایڈریسز کو مسترد کرتے ہیں؛ `mpath-pubip` اور `mpath-doh` بھی اسی جانچ کو دوبارہ استعمال کرتے ہیں۔

`LinkMeta` بائنڈنگ کے بعد تبدیل نہ ہونے والی وضاحت ہے: لنک نمبر `id`، قسم `kind`، صلاحیتیں `caps`، ایک پیکیج کی زیادہ سے زیادہ حد `mtu`، GSO کے زیادہ سے زیادہ سگمنٹس `gso_max_seg` اور مقامی ایڈریس `local`۔

### اختیاری IP انکوڈنگ/ڈیکوڈنگ

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` ایک بائٹ فیملی ٹیگ (`0` / `4` / `6`) + 4/16 بائٹ ایڈریس کوڈنگ کے ذریعے اختیاری IPv4/IPv6 اینڈ پوائنٹس کو انکوڈ کرتے ہیں، تاکہ `bbb` اور `msync` کے کنٹرول پلین میسجز میں دوبارہ استعمال کیا جا سکے۔

### `LinkKind` اور `LinkCaps`

`LinkKind` میں `UdpV4` / `UdpV6` / `UdpDual`، `TcpV4` / `TcpV6` / `TcpDual`، `Relay`، `Overlay`، `InMemory` اور `Custom` شامل ہیں؛ `is_udp` / `is_tcp` / `is_socket` شاخ بندی کے لیے استعمال ہوتے ہیں۔

`LinkCaps` ایک `u16` صلاحیتی بٹس ہے:

- `BATCH_SEND` / `BATCH_RECV`: بیچ ارسال و استقبال۔
- `GSO` / `GRO`: ارسال سگمنٹ اَن لوڈنگ اور وصولی کا اجتماع۔
- `ECN`: ECN ٹیگ کو پڑھنے اور لکھنے کی صلاحیت۔
- `IPV6`: IPv6 لنک۔
- `LOCAL_ONLY`: صرف مقامی مشین پر دستیاب۔
- `RELIABLE_STREAM`: قابلِ اعتماد منظم اسٹریم کیئریر؛ پیکیج سطح کی دوبارہ ارسال اور کنجیشن کنٹرول کو چھوڑا جاتا ہے۔
- `MULTIPLEX_RELAY`: ریلی ملٹی پلیکسنگ فریم فارمیٹ۔
- `MAY_FRAGMENT`: فریگمنٹ نہ ہونے کی ضمانت ممکن نہیں؛ اوپر کی جانب MTU ڈٹیکشن چھوڑی جاتی ہے۔

### `RxMeta`

وصولی مکمل ہونے کی میٹا معلومات: `len` مؤثر بائٹس کی تعداد، `src` مخالف فریق کا ایڈریس، `gso_seg` اجتماعی سگمنٹس کی تعداد، `ecn` ECN بٹس، `head` پلین ٹیکسٹ کا ابتدائی آف سیٹ اور `buf_idx` سلاٹ انڈیکس۔ `plain` بغیر اَن لوڈنگ معلومات کے ڈیفالٹ قدر تشکیل دیتا ہے۔

### `AsyncLink` اور `OwnedBuf`

`OwnedBuf` پول شدہ بفر کی ملکیت کا انتزاع ہے: `as_slice` / `as_mut_slice`، `clear`، `copy_from`، `try_copy_from` (ناکافی گنجائش پر `false` واپس کرتا ہے)، `truncate`، `capacity`، اور اختیاری طور پر `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`۔ `Vec<u8>` اس فیچر کو پہلے سے نافذ کر چکا ہے۔

`AsyncLink<B: OwnedBuf>` کسی رن ٹائم سے وابستہ نہیں ہوتا، اور واپس کیے گئے فیوچر پر `Send` پابندی نہیں ہوتی:

- `meta`: `&LinkMeta` واپس کرتا ہے۔
- `send_to(dst, buf)` / `recv_from(buf)`: ارسال/استقبال کے بعد بفر واپس کیا جاتا ہے، اور `(نتیجہ، buf)` واپس کیا جاتا ہے۔
- `recv_meta_from(buf)`: `RxMeta` کے ساتھ ڈیٹا وصول کرتا ہے؛ `recv_meta_bytes` براہِ راست `BytesMut` میں ڈیٹا وصول کرتا ہے، اور غیر قابلِ حمایت بیک اینڈز `Unsupported` واپس کرتے ہیں۔
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: غیر مسدود تیز راستے؛ `None` کا مطلب `WouldBlock` یا عدم حمایت ہے۔
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: سر کے لیے جگہ مختص کرنا، مقامی طور پر پیکیجنگ کرنا اور پہلے سے تیار بفر بھیجنا۔
