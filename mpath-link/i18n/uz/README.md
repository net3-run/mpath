# Ishlash vaqtida datagram kanali yo'q

Transport qatlami uchun soket amalga oshirishidan ajratilgan kanal modelini belgilaydi: `LinkAddr` / `LinkMeta` manzil, MTU va imkoniyatlarni, `AsyncLink` / `OwnedBuf` esa egalikni qaytarish usulidagi asinxron yuborish va qabul qilishni tavsiflaydi.

Ko'p yo'l mexanizmi `LinkAddr` asosida kanalni tanlaydi, `LinkCaps` asosida partiyaviy ishlash, GSO, ECN va MTU kashif qilinganini belgilaydi; pastki qatlamning UDP, TCP, relay yoki xotira halqasi ekanini bilishi shart emas.

Chiziqli format [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) orqali amalga oshiriladi; asinxron haydovchi [hio](https://atomgit.com/net3/hio) bilan ulanishi mumkin.

## Ishlatish va interfeyslar

```rust
//! `LinkAddr` va `LinkMeta` ni tuzish hamda ularni o'zaro kodlash-dekodlashni namoyish etadi.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Kodlanganidan keyin ayni buferdan dekodlanganda manzil to'liq tiklanishi kerak
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Kanalni bog'lashda statik metama'lumotlar bir martada to'ldiriladi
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

### `LinkAddr` va `LinkMeta`

`LinkAddr` turli kanal manzillarini yagona tuzilishda ifodalaydi: `kind`, `port_hint`, 16 baytli `ip` (IPv4 `::ffff:a.b.c.d` ko'rinishida saqlanadi) va `scope_id`; doimiy uzunlikdagi kodlash `ADDR_WIRE_LEN` baytni egallaydi.

`unspec(kind)` joy egallaydigan manzilni yaratadi; `loopback_v4(port)` testlar va halqa mezonlari uchun `127.0.0.1` IPv4 halqa kanal manzilini tuzadi; `from_socket_addr` / `from_tcp_addr` `SocketAddr` dan manzil hosil qiladi; `to_socket_addr` faqat UDP/TCP manzillari uchun natija qaytaradi; `is_v4_mapped` IPv4 tasvirlanish prefiksini aniqlaydi.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` manzil global yo'llanadimi, deb aniqlaydi; xususiy tarmoq segmentlari, CGNAT, Fake-IP, halqa, kanal ichki va hujjat manzillarini istisno qiladi; `mpath-pubip` va `mpath-doh` ham ushbu tekshiruvlardan foydalanadi.

`LinkMeta` bog'langanidan keyin o'zgarmaydigan tavsifdir: kanal raqami `id`, turi `kind`, imkoniyatlari `caps`, bitta paketdagi maksimal hajm `mtu`, GSO ning maksimal segmentlar soni `gso_max_seg` va mahalliy manzil `local`.

### Ixtiyoriy IP kodlash-dekodlash

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 baytli oila belgisi (`0` / `4` / `6`) + 4/16 baytli manzil kodlashi orqali ixtiyoriy IPv4/IPv6 tugunini ifodalaydi; bundan `bbb` va `msync` ning boshqaruv qatlami xabarlari uchun foydalaniladi.

### `LinkKind` va `LinkCaps`

`LinkKind` quyidagilarni qamrab oladi: `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` va `Custom`; `is_udp` / `is_tcp` / `is_socket` tarmoqlash uchun ishlatiladi.

`LinkCaps` — `u16` turidagi imkoniyat bitlari:

- `BATCH_SEND` / `BATCH_RECV`: partiyaviy yuborish va qabul qilish.
- `GSO` / `GRO`: yuborishda segmentlarni yukdan ozod qilish va qabulda ularni birlashtirish.
- `ECN`: ECN belgilarini o'qish va yozish mumkin.
- `IPV6`: IPv6 kanali.
- `LOCAL_ONLY`: faqat mahalliy foydalanish mumkin.
- `RELIABLE_STREAM`: ishonchli va tartibli oqim tashuvchisi; paket darajasidagi qayta yuborish va siqilish nazoratini o'tkazib yuboradi.
- `MULTIPLEX_RELAY`: relay ko'p qo'llanma ramka formati.
- `MAY_FRAGMENT`: fragmentatsiyasiz ishlash kafolatlanmaydi; yuqori darajadagi MTU kashif qilinganini o'tkazib yuboradi.

### `RxMeta`

Qabul tugagandagi metama'lumotlar: `len` — amaldagi baytlar soni, `src` — qarshi tomon manzili, `gso_seg` — birlashtirilgan segmentlar soni, `ecn` — ECN biti, `head` — shifrlanmagan ma'lumot boshlanadigan ofset va `buf_idx` — uyachalar indeksi. `plain` yukdan ozod qilish ma'lumotlari bo'lmagan standart qiymatni yaratadi.

### `AsyncLink` va `OwnedBuf`

`OwnedBuf` — buferlar bazasidagi egallik abstraksiyasi: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (sig'im yetmasa `false` qaytaradi), `truncate`, `capacity`, shuningdek ixtiyoriy `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` ushbu xususiyatni allaqachon amalga oshirgan.

`AsyncLink<B: OwnedBuf>` ishlash vaqtiga bog'lanmaydi va qaytariladigan future `Send` cheklovsiz:

- `meta`: `&LinkMeta` ni qaytaradi.
- `send_to(dst, buf)` / `recv_from(buf)`: yuborish yoki qabul qilishdan keyin bufer qaytariladi, `(natija, buf)` qaytariladi.
- `recv_meta_from(buf)`: `RxMeta` bilan birga qabul qiladi; `recv_meta_bytes` esa ma'lumotlarni to'g'ridan-to'g'ri `BytesMut` ga qabul qiladi, qo'llab-quvvatlanmaydigan backend `Unsupported` qaytaradi.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: to'silmagan tezkor yo'llar; `None` — `WouldBlock` yoki qo'llab-quvvatlanmaslikni bildiradi.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: bosh qism uchun joy ajratish, joyida muhrlash va tayyorlangan buferlarni yuborish.
