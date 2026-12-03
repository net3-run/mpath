# Terminal Durum Otomati, Durum Eşitleme ve Yerel Tahmin

`bbb-term`, sıfır çalışma zamanı ve dış I/O'suz bir terminal motorudur; VT500/xterm/OSC ayrıştırıcısı, ekran fark algoritması, durum eşitleme protokolü (SSP) ve adaptif tuş tahmini bileşenlerinden oluşur; sıkıştırma kodlaması [autozstd](https://crates.io/crates/autozstd) ve [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ile tamamlanır.

Sunucu tarafı terminal çıktısını ızgara durumuna ayırt eder ve yalnızca ekran fark karelerini iletir; istemci, paket kaybı, gezinme veya yüksek gecikmeli ağlarda bile tutarlı bir görsele yakınsar.

## Performans

${ ./bench/overview.md }

## Kullanım ve Arayüz

```rust
//! `SspHost`, `SspClient`'e parçalı eşitleme, ekran fark ve yerel girdi tahmini demo.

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

  // İstemci tuşları kuyruğa alır ve yerel görüntü katmanında anında adaptif tahmin yankısı yapar
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Uzaktaki PTY karakterleri yankılar, SSP sıkıştırmalı durum parçacıklarını paketler
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // İstemci durum parçacıklarını yeniden derler ve onaylanmış yerel tahminleri yakınsatır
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

  // Artımsal durum karelerini kodlar ve yerelde oynatır, ardından terminali tazelemek için ANSI denetim dizileri üretir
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

### Terminal Ayrıştırma ve Ekran Izgarası

- `VtParser::feed`: ASCII ardışık yazdırılabilir bölümleri ile CSI / OSC / SGR / DECRQM / Kitty klavye protokolü / `DECSCUSR` imleç stili dizilerini tarar ve `Screen`'i günceller; DEC sekme karakter kümesi, `IRM` ekleme modu, özel sekme konumları, kaydırma bölgesi içindeki `CUU`/`CUD` sınır sıkıştırması ve `?5` ters görüntü, `?1007` alternatif ekran, `?1048` imleç saklama gibi modları işler.
- `Screen`: Birincil/yedek tamponlar ve kaydırma bölgelerini yönetir; her `Cell` sabit 8 bayttır, renkler ekrana paylaşılan `StyleTable`'de saklanır, 200×60 ekran yaklaşık 96 KiB'dir.
- Grafi kümesi: Bileşik ses sembolü, `U+200D` sıfır genişlik bağlayıcısı, `U+FE0F` varyant seçici ve bölgesel bayraklar; ayrıştırma, fark miktarı ve ANSI işlemede bütünlüğünü korur; salt metin satırları ek bellek ayırmaz.

### Durum Farkı ve Terminal Dizi İşleme

- `encode_diff_to_vec` / `decode_apply_diff`: Satır düzeyi kirli bölge ve minimal kaydırma ipucunun artımsal kare kodlama/çözmesi.
- `render_ansi`: Doğrudan `Vec<u8>`'e yazar; yalnızca minimal imleç konumlandırma, renk geçişi, yerel silme ve tekrar karakter `REP` dizileri üretir; `DECSCNM` ters görüntü ve `?1007` alternatif ekran, mod değişikliğiyle dış terminalde senkronize edilir.

### Durum Eşitleme Protokolü ve Girdi Tahmini

- `SspHost` / `SspClient`: 8 ms birleştirme penceresi, hat hızına göre geri çekilen yeniden iletim kare parçaları, onay yakınsaması ve terminal boyutu eşitlemesi sağlar; `DEC 2026` eşit çıktısı sırasında tüm kareleri toplar, kare kaybı sonrası öncelikli olarak onaylanmış anlık görüntüden yeniden iletir.
- `PredictionEngine`: `Adaptive`, `Always`, `Never`, `Experimental` olmak üzere dört modu destekler. Satır içi ekleme ve geri alma, imleç sonrasındaki metni toplu olarak sağa veya sola kaydırır; geniş karakter ve grafi kümelerinin bulunduğu satırlarda kapsamaya dönüştürülür; yeni karakterler sol hücrenin stilini devralır, sunucu onayından sonra gerçek stil yayılır. Eşleşme hatası yalnızca o tahmin neslini ve daha geç nesilleri geçersiz kılar; şifre alanı gibi yankısız senaryolarda asla onaylanmaz; onaylanmadan tahmin kapatılmaz (histerezis), uzun süre onaylanmazsa alt çizgi ile takılma uyarısı gösterilir. `StatusBanner`, yeniden bağlanma ve zayıf ağ uyarı şeridi işleyebilir.

## Performans Değerlendirmesi Ayrıntıları

${ ./bench/detail.md }
