# Mesin Kondisi Terminal, Sinkronisasi Kondisi, dan Prediksi Lokal

`bbb-term` adalah mesin terminal dengan nol runtime dan tanpa I/O eksternal, yang terdiri dari parser VT500/xterm/OSC, algoritma diferensiasi layar, protokol sinkronisasi kondisi (SSP), dan prediksi tombol adaptif, menggunakan [autozstd](https://crates.io/crates/autozstd) dan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) untuk kompresi dan pengkodean.

Sisi server menganalisis output terminal menjadi kondisi grid dan hanya mengirim snapshot diferensial layar; klien tetap dapat konvergen ke tampilan yang konsisten meskipun terjadi hilangnya paket, roaming, atau jaringan dengan latensi tinggi.

## Performa

${ ./bench/overview.md }

## Penggunaan dan Antarmuka

```rust
//! Mendemonstrasikan `SspHost`, sinkronisasi fraksi ke `SspClient`, diferensiasi layar, dan prediksi input lokal.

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

  // Klien mengantrekan tombol dan segera melakukan prediksi tampilan adaptif di lapisan tampilan lokal
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // PTY jauh menampilkan karakter yang di-echo, memaketkan fraksi kondisi kompres SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klien merakit ulang fraksi kondisi dan mengonfirmasi prediksi lokal yang sudah terverifikasi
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

  // Mengkodekan frame kondisi inkremental dan memutar di lokal, lalu menghasilkan urutan kontrol ANSI untuk memperbarui terminal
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

### Penanganan Terminal dan Grid Layar

- `VtParser::feed`: memindai segmen ASCII yang dapat dicetak secara beruntun serta urutan CSI / OSC / SGR / DECRQM / protokol keyboard Kitty / `DECSCUSR` dan memperbarui `Screen`; menangani set karakter tab DEC, mode sisip `IRM`, posisi tab kustom, penjepitan batas `CUU`/`CUD` di dalam area gulir, serta mode `?5` inversi, `?1007` gulir alternatif, dan `?1048` penyimpanan kursor.
- `Screen`: memelihara buffer utama dan cadangan serta area gulir; setiap sel `Cell` berukuran tetap 8 byte, warna disimpan di `StyleTable` yang dibagi per layar, layar 200×60 sekitar 96 KiB.
- Klaster grafem: diaksritik gabungan, `U+200D` zero-width joiner, `U+FE0F` varian selector, dan bendera regional tetap utuh dalam proses analisis, diferensiasi, dan rendering ANSI; baris teks murni tidak mengalokasikan memori tambahan.

### Diferensiasi Kondisi dan Rendering Urutan Terminal

- `encode_diff_to_vec` / `decode_apply_diff`: enkoding dan dekoding frame inkremental untuk area kotor tingkat baris dan petunjuk gulir minimum.
- `render_ansi`: menulis langsung ke `Vec<u8>`, hanya mengeluarkan penempatan kursor minimum, perubahan warna, penghapusan lokal, dan urutan karakter berulang `REP`; inversi `DECSCNM` dan gulir alternatif `?1007` disinkronkan ke terminal luar seiring perubahan mode.

### Protokol Sinkronisasi Kondisi dan Prediksi Input

- `SspHost` / `SspClient`: menyediakan jendela penggabungan 8 ms, fraksi frame dengan penundaan transmisi ulang berdasarkan kecepatan jalur, konvergensi konfirmasi, dan sinkronisasi ukuran terminal; selama output sinkronisasi `DEC 2026`, seluruh frame diagregasi; setelah kehilangan frame, prioritas untuk mengirim ulang dari snapshot yang terkonfirmasi.
- `PredictionEngine`: mendukung empat mode `Adaptive`, `Always`, `Never`, dan `Experimental`. Sisip dalam baris dan backspace akan menggeser seluruh teks setelah kursor ke kanan atau ke kiri; baris yang mengandung karakter lebar atau klaster grafem mereduksi menjadi penimpaan; karakter baru mewarisi gaya sel di sebelah kiri, dan setelah server mengonfirmasi, gaya asli baru disebarkan. Ketidakcocokan hanya membatalkan generasi prediksi tersebut dan generasi setelahnya; skenario tanpa tampilan seperti kotak kata sandi tidak akan pernah terkonfirmasi; sebelum konfirmasi, prediksi tidak ditutup (histeresis), dan jika tidak terkonfirmasi dalam waktu lama, garis bawah digunakan untuk menunjukkan keterlambatan. `StatusBanner` dapat merender banner peringatan koneksi ulang dan jaringan lemah.

## Rincian Evaluasi Performa

${ ./bench/detail.md }
