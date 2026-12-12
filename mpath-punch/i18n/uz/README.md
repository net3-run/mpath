# Ijrodan mustaqil NAT teshish muvofiqlashtirishi

`mpath-punch` NAT dan keyin ikkita yo'lni ochishdan mas'ul: ikkala tomonning NAT turlari va nomzod manzillarini almashinadi, to'g'ridan-to'g'ri, konus, simmetrik yoki relay strategiyasini tanlaydi, tadqiqot muvaffaqiyatli bo'lsa, sessiyaga to'g'ridan-to'g'ri topshiriladigan kanalni beradi; UDP ishlamasa, TCP bir vaqtda ochilishiga o'tish mumkin.

crate o'zi socket va soatga tegmasadi, barcha I/O `PunchHost` orqali, barcha signallar `PunchSignal` orqali kiritiladi, shuning uchun bir xil strategiya haqiqiy `hio` ijro muhitida [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) yoki aniqsimulyatsiya [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) da ishlashi mumkin.

## Foydalanish va interfeys

```rust
//! Ikkala tomonning NAT turi asosida teshish strategiyasini tanlash va tadqiqot xabarlari tekshirish namoyishi.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // KONUS NAT bashorat qilinadigan simmetrik NAT uchun simmetrik tomon port bashoratidan foydalanadi
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Tadqiqot paketi 32 baytga mustahkamlangan, magic va CRC32 tekshiruv bilan
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Qarama-qarshi tomon o'z nonce'ini qaytarib Pong javob yuboradi
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

To'liq kod [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) da.

### Strategiyaning tanlanishi

`select_punch_method(local, remote)` ikkala tomonning `NatType` dan `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) ga qoldiradi, keyin qaror jadvali orqali `PunchMethod` oladi:

- `Direct`: Ikkala tomon ham ommaviy tarmoqda, to'g'ridan-to'g'ri ulanish.
- `Cone`: Bir tomon ochiq yoki ikkala tomon ham konus.
- `SymToCone`: KONUS va simmetrik kombinatsiya.
- `BothEasySym`: Ikkala tomon ham bashorat qilinadigan simmetrik NAT.
- `TcpSimOpen`: Chaqiruvchi tomon UDP yo'li ishlamasa `TcpPuncher` ni alohida tanlashi kerak, qaror jadvali uni qaytarmaydi.
- `RelayOnly`: Bir tomon noma'lum yoki qattiq simmetrik, faqat relay orqali.

### `PunchProfile` va nomzod manzillar

`PunchProfile` `nat`, bashorat qadami `stride`, to'qnashuv hal qilish uchun `nonce` va eng ko'p `MAX_CANDIDATE_CNT` ta `Candidate` ni olib boradi. `Candidate` `LinkAddr`, ustuvorlik va aks etgan manzil yoki yo'qlig'idan iborat. `Encode` / `Decode` ni amalga oshiradi, boshqaruv xabari yuklamasiga to'g'ridan-to'g'ri joylashtirish mumkin.

### `PunchPacket`

32 baytga mustahkamlangan tadqiqot paketi, magic va versiyadan keyin `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, oxirgi 4 bayt CRC32.

- `ping(session_token, sender_nonce, seq)` tadqiqotini yaratadi.
- `pong(local_nonce)` javobini yaratadi.
- `encode_to(buf)` yozib, uzunlikni qaytaradi.
- `decode_verify(pkt)` uzunlik, magic, versiya va CRC32 ni tekshiradi.

### `PunchCoordinator`

Bir marta teshish muvofiqlashtirishining to'liq jarayoni:

- `negotiate(signal, local, req_id)` `PunchProfile` almashinadi, `nonce` o'lchamiga asosan `GlareRole` olinadi, va uzoq tomon profili, tanlangan uslub hamda rol qaytariladi.
- `run_strategy(peer_key, role, ctx, strategy)` chekinish, qora ro'yxat va simmetrik teshish mutex himoyasi ostida strategiya bajariladi, `Vec<PunchedPath>` qaytariladi.

`resolve_glare` — aniq bir vaqtda ishga tushirish qarori. `PunchBackoff` muvaffaqatsizliklar soniga asoslanib eksponental chekinish, `PunchBlacklist` ketma-ket muvaffaqatsizliklardan keyin qarama-qarshi tomonni vaqtincha bloklash, `SymPunchLock` bir vaqtda faqat bir og'ir simmetrik teshish ishlatilishini ta'minlaydi.

### Ichki strategiyalar

- `ConePuncher`: Nomzod manzillar almashgach, ikki tomonlama tadqiqot yuboriladi, konus NAT uchun mos.
- `SymPuncher`: `sym_to_cone()` konusdan simmetrikka, `both_easy_sym()` ikkala tomon bashorat qilinadigan simmetrik; ichki `PortSpray` bashorat portlari atrofida sepan.
- `TcpPuncher`: Bir xil lokal portni TCP bir vaqtda ochish va ulanishni tasdiqlash uchun qayta ishlatiladi.

Ularning barchasi `PunchStrategy` ni amalga oshiradi, `method`, `signal_range`, `initiate` va `respond` ni taqdim etadi, `PunchCoordinator` tomonidan chaqiriladi.

### `PunchHost` va `PunchSignal`

`PunchHost` I/O va soatni abstraktlaydi: buffer ajratish/qaytarish, UDP bog'lash, port puli bog'lash, TCP bir vaqtda ochish, uyqu, joriy vaqt, aks etgan manzil va TTL sozlash. Haqiqiy implementatsiya `mpath-hio` da `HioPunchHost` va `ObfsPunchHost`, simulyatsiya implementatsiyasi `SimPunchHost` da.

`PunchSignal` faqat `ControlMsg` yuborish va qabul qilishni talab qiladi. `CtlPunchSignal` istalgan `mpath_ctl::ControlChannel` ni signal kanaliga moslash mumkin.

### Aloqador crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT turlari va qadamlar.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Boshqaruv xabarlari va signal kanallari.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Kanal va manzil abstraksiyasi.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Ҳақиқий socket хости.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Детерминистик хост ва NAT симуляцияси.
