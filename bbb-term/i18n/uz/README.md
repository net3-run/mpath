# Terminal holat avtomati, holat sinxronizatsiyasi va lokal prognoz

`bbb-term` — nol ish vaqtiga ega, tashqi I/Oʻsiz terminal dvigateli; u VT500/xterm/OSC parserlar, ekran farq algoritmi, holat sinxronizatsiya protokoli (SSP) va moslashuvchan tugma prognozlaridan iborat boʻlib, siqish kodlashni [autozstd](https://crates.io/crates/autozstd) va [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) yordamida amalga oshiradi.

Server terminal chiqishini toʻrma holatiga tahlil qilib, faqat ekran differensial snaryadlarini uzatadi; mijoz paket yoʻqotilishida, roaming yoki yuqori latent tarmoqlarda ham bir hil rasmga yaqinlashishga qodir.

## Ishlash sifati

${ ./bench/overview.md }

## Ishlatish va interfeys

```rust
//! `SspHost`, `SspClient`ga boʻlak sinxronizatsiya, ekran farqi va lokal kiritish prognozini koʻrsatish.

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // Mijoz tomonida tugma bosishlar navbatga qoʻyiladi va mahalliy ekran qatlamida moslashuvchan prognoz qaytarish darhol amalga oshiriladi
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Uzoq masofadagi PTY belgilar qaytarishini qabul qilib, SSP siqilgan holat boʻlaklarini toʻplaydi
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Mijoz tomonida halat boʻlaklarini qayta tuzib, tasdiqlangan mahalliy prognozlarni yakunlaydi
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // Inkremental halat freymelarini kodlab mahalliy qayta oʻqish, soʻngra terminalni yangilash uchun ANSI boshqaruv ketma-ketliklarini generatsiya qilish
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### Terminal tahlili va ekran toʻri

- `VtParser::feed`: ASCII uzluksiz chop etiladigan boʻlimlar hamda CSI / OSC / SGR / DECRQM / Kitty klaviatura protokoli / `DECSCUSR` kursor uslub ketma-ketliklarini skanerlab `Screen`ni yangilaydi; DEC tab belgilar toʻplami, `IRM` kiritish rejimi, maxsus tab pozitsiyalari, aylanuv sohasidagi `CUU`/`CUD` chegaralarni toʻgʻrilash, shuningdek `?5` teskari koʻrsatish, `?1007` almashinuvchi ekran, `?1048` kursor saqlash kabi rejlarni ishlaydi.
- `Screen`: asosiy va zaxira buferlar hamda aylanuv sohasini saqlaydi; har bir `Cell` hujayrasi 8 bayt boʻylab beriladi, ranglar ekran boʻyicha umumiy `StyleTable`ga saqlanadi, 200×60 ekran taxminan 96 KiB band qiladi.
- Grafem klasterlari: birlashtirilgan fonetika, `U+200D` nol enli ulanish, `U+FE0F` variant tanlovchisi va hududiy bayroqlar tahlil, differensial miqdor va ANSI renderlashda butunlikni saqlaydi; sof matn qatorlari uchun qoʻshimcha xotira ajratilmaydi.

### Halat farqlari va terminal ketma-ketliklari renderlashi

- `encode_diff_to_vec` / `decode_apply_diff`: qator darajasidagi iflos hududlar va minimal aylanuv koʻrsatmalari uchun inkremental freymelar kodlash/dekodlash.
- `render_ansi`: toʻgʻridan-toʻgʻri `Vec<u8>`ga yozadi, faqat minimal kursor pozitsiyalash, rang almashtirish, mahalliy tozalash va takrorlanuvchi belgilar `REP` ketma-ketliklarini chiqaradi; `DECSCNM` teskari koʻrsatish va `?1007` almashinuvchi ekran rejim oʻzgarishlari bilan tashqi terminalga sinxronlashtiriladi.

### Halat sinxronizatsiya protokoli va kirish prognozi

- `SspHost` / `SspClient`: 8 ms birlashtirish oynasi, chiziq tezligiga qarab kechiktirilgan qayta yuborish freyma boʻlaklari, tasdiqlash yakunlanishi va terminal oʻlchami sinxronizatsiyasini taʻminlaydi; `DEC 2026` sinxron chiqarish paytida butun freymalarni toʻplash, freym yoʻqotilgandan soʻng tasdiqlangan snapshotdan qayta yuborish ustuvorlikka ega boʻladi.
- `PredictionEngine`: `Adaptive`, `Always`, `Never`, `Experimental` toʻrt rejimni qoʻllab-quvvatlaydi. Qator ichida kiritish va backspace kursordan keyingi matnni toʻliq oʻngga yoki chapga siljitadi; keng belgilar va grafem klasterlari joylashgan qatorlarda qoplash rejimiga oʻtiladi; yangi belgilar chap hujayra uslubini davom ettiradi, server tasdigʻidan soʻng haqiqiy uslub tarqatiladi. Mos kelmaslik faqat shu prognoz avlodi va undan keyingi avlodlarni bekor qiladi, parol kiritish kabi qaytarilmas manzalarda tasdiqlash hech qachon amalga oshmaydi; tasdiqlangunga qadar prognoz yopilmaydi (sterjilik), uzoq vaqt tasdiqlanmaganida pastki chiziq orqali sekinlik koʻrsatiladi. `StatusBanner` qayta ulanish va zaif tarmoq bildirishlari uchun banner ch

## Unumdorlikni baholash tafsilotlari

${ ./bench/detail.md }
