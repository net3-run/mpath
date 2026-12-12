# NAT xatti-harakatlarini tasniflash va STUN kodlash-dekodlash

`mpath-nat` I/O ishlatmaydigan NAT aniqlash kutubxonasi: STUN tekshiruvi natijasida olingan karta qilingan manzillarni 9 xil NAT xatti-harakatiga ajratadi va port siljishiga qarab simmetrik NATning oldindan aytib bo‘ladiganligini hamda to‘g‘ridan-to‘g‘ri teshish mumkinligini aniqlaydi.

Xuddi shu crate shuningdek RFC 5389 STUN bog‘lanish paketlarini kodlash-dekodlash, NAT-PMP va PCP port karta qilish paketlarini tahlil qilish, hamda bir vaqtda olib boriladigan tekshiruvlarda qayta ishlatiladigan EWMA va xedj kechikishini hisoblashni taqdim etadi.

## Foydalanish va interfeys

```rust
//! STUN bog‘lanish paketlarini kodlash-dekodlash va NAT xatti-harakatlarini tasniflashni namoyish etadi.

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

  // So‘rovni kodlab, qayta o‘qish orqali FINGERPRINT va maydonlarning mosligini tekshirish
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Karta qilingan manzilni o‘z ichiga olgan javobni tuzish va uning kodini ochish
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

  // Kuzatuv natijalari asosida NAT xatti-harakatini aniqlash: karta qilingan manzil o‘zgarmagan va IP/port o‘zgarganiga oid javob olinmagan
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

To‘liq kodni [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) da ko‘rish mumkin.

### `NatType`

RFC 5780 va qadami oldindan aytib bo‘ladigan simmetrik NATga moslashtirilgan 9 ta qiymatli enum:

- `OpenInternet`: mahalliy ommaviy manzil karta qilingan manzil bilan bir xil.
- `NoPat`: ommaviy IP, lekin port 1:1 nisbatda o‘zgartirilgan.
- `FullCone`, `Restricted`, `PortRestricted`: uchlardan mustaqil karta qiluvchi konus shaklidagi NAT; farqi kiruvchi trafikni filtrlash shartlarida.
- `Symmetric`: karta qilingan port maqsad manziliga qarab o‘zgaradi, siljishni oldindan aytib bo‘lmaydi.
- `SymUdpFirewall`: faqat chiquvchi trafik yozuvi mavjud maqsadlarga ruxsat beradi; karta qilishning o‘zi maqsadga qarab o‘zgarmaydi.
- `SymmetricEasyInc`, `SymmetricEasyDec`: port belgilangan musbat/manfiy qadam bilan oshadi; oldindan aytib bo‘ladi va portlarni spray qilishda ishlatiladi.

Aniqlashga yordamchi funksiyalar: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serializatsiya uchun `as_u8` / `from_u8` ishlatiladi; `Encode` / `Decode` amalga oshirilgan.

### `NatClassifier`

`NatProbeInput` bitta tekshiruvning barcha dastlabki kuzatuvlarini qabul qiladi:

- `local_addr`: mahalliy bog‘lanish manzili.
- `mapped_primary`: asosiy STUN uchi bildirgan tashqi manzil.
- `mapped_other`: xuddi shu mahalliy socket orqali ikkinchi STUN uchiga so‘rov yuborish natijasida olingan karta qilingan manzil.
- `mapped_stun_li`: so‘rovlar tartibiga ko‘ra qayd etilgan bir nechta mustaqil STUN karta qilingan manzili.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 bo‘yicha IP/port o‘zgarganini bildiruvchi javob paketlari kelib tushgan-tushmaganligi.
- `port_sample_li`: ketma-ket bir necha marta bog‘lanish natijasida olingan karta qilingan portlar; qadamni aniqlash uchun ishlatiladi.

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` ni qaytaradi. `stride` — aniqlangan port qadami; aniqlab bo‘lmasa, 0 bo‘ladi.

### STUN paketlari

`StunReq` Binding Requestni ifodalaydi; maydonlari 12 baytli `tx_id`, `change_ip`, `change_port` va `add_fingerprint`. `encode_to(&mut buf)` paketni yozadi va uzunligini qaytaradi; `decode_from(pkt)` magic cookie va FINGERPRINTni tekshiradi. `StunResp` ikkita ixtiyoriy uchni — `mapped` va `other`ni o‘z ichiga oladi; kodlash-dekodlash interfeyslari bir xil.

### Port karta qilish

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP so‘rovini, `encode_pcp` PCP so‘rovini hosil qiladi.
- `decode_natpmp_map` / `decode_pcp_map`: javoblarni tahlil qilib, `MapLease` yoki `PcpMapResponse`ni oladi.
- `renew_after_sec`: ijara muddatiga qarab yangilash vaqtini beradi.

### Kechikishni baholash

`EwmaRtt` `record_ok(rtt_us)` orqali muvaffaqiyatli namunalarni jamlaydi (alpha — 1/4), `record_fail(now_ns)` eksponensial orqaga chekinish bilan sovutish holatiga o‘tadi, `in_cooldown` esa hali ham sovutishda ekanini tekshiradi.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTTning p75 qiymatini 1.5 ga ko‘paytiradi va uni berilgan oraliqda cheklaydi; bir vaqtda yuboriladigan so‘rovlar uchun xedj kechikishi sifatida ishlatiladi. Namuna bo‘lmasa, `fallback` qaytariladi.

### Tegishli crate'lar

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ikkilik o‘qish-yozish va `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): tasniflash natijalaridan foydalanib, teshish strategiyasini tanlaydi.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9 holatli NAT shlyuzini simulyatsiya qiladi.
