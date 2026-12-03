# Mesin keadaan terminal, penyelarasan keadaan dan ramalan tempatan

`bbb-term` ialah enjin terminal sifar masa laksana, tiada I/O luaran, yang dibina daripada penterjemah VT500/xterm/OSC, algoritma perbezaan skrin, protokol penyelarasan keadaan (SSP) dan ramalan pusingan adaptif, menggunakan [autozstd](https://crates.io/crates/autozstd) dan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) untuk pengekodan mampatan.

Pelayan menerjemahkan keluaran terminal kepada keadaan grid, hanya menghantar potret perbezaan skrin, dan klien masih boleh mengonvergen kepada paparan yang konsisten walaupun dalam rangkaian yang mengalami kehilangan bungkusan, roaming atau kelewatan tinggi.

## Prestasi

${ ./bench/overview.md }

## Penggunaan dan antara muka

```rust
//! Demonstrasi `SspHost`, penyelarasan sekat kepada `SspClient`, perbezaan skrin dan ramalan input tempatan.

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

  // Klien mengbaris pusingan dan serta-merta melakukan gema ramalan adaptif pada lapisan paparan tempatan
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // PTY jarak jauh menggemakan watak, membungkus sekat keadaan SSP termampat
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klien menyusun semula sekat keadaan dan mengonvergen ramalan tempatan yang telah disahkan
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

  // Mencode bingkai keadaan inkremental dan main semula secara tempatan, kemudian jana siri kawalan ANSI untuk menyegarkan terminal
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

### Penterjemahan terminal dan grid skrin

- `VtParser::feed`: mengimbas segmen boleh cetakan ASCII bersambung dan siri CSI / OSC / SGR / DECRQM / protokol papan kekunci Kitty / gaya kursor `DECSCUSR` kemudian kemas kini `Screen`; menangani set watak tab DEC, mod penyisipan `IRM`, pos tab tersuai, pengencangan sempadan `CUU`/`CUD` dalam zon skrol, serta mod seperti `?5` invers, `?1007` skrin tamsul bergantian, `?1048` simpanan kursor.
- `Screen`: mengurus penimpan utama dan cadangan serta kawasan skrol; setiap sel `Cell` tetap 8 bait, warna disimpan dalam `StyleTable` yang dikongsi setiap skrin, skrin 200×60kira 96 KiB.
- Kluster grafema: tanda diakritik tersusun, sambungan lebar sifar `U+200D`, penunjuk variasi `U+FE0F` dan bendera wilayah kekal utuh dalam penterjemahan, kuantiti perbezaan dan litaran ANSI; baris teks tulen tidak memperuntukkan memori tambahan.

### Perbezaan keadaan dan pendaraian siri terminal

- `encode_diff_to_vec` / `decode_apply_diff`: penkodean dan penyahcodean bingkai inkremental untuk zon kotor peringkat baris dan penanda skrol minimum.
- `render_ansi`: menulis terus ke `Vec<u8>`, hanya mengeluarkan kedudukan kursor minimum, pengalihan warna, penghapusan tempatan dan siri watak berulang `REP`; invers `DECSCNM` dan skrin tamsul bergantian `?1007` diselaraskan ke terminal luar mengikut perubahan mod.

### Protokol penyelarasan keadaan dan ramalan input

- `SspHost` / `SspClient`: menyediakan tetingkap penggabungan 8 ms, sekat bingkai yang mengundur mengikut halaju talian untuk penghantaran semula, pengonvergen pengesahan dan penyelarasan saiz terminal; semasa output segerak `DEC 2026`, mengagregasi seluruh bingkai, dan selepas kehilangan bingkai, utamakan penghantaran semula daripada potret yang telah disahkan.
- `PredictionEngine`: menyokong empat mod `Adaptive`, `Always`, `Never`, `Experimental`. Penyisipan dalam baris dan backspace akan mengalihkan keseluruhan teks selepas kursor ke kanan atau ke kiri; baris yang mengandungi watak lebar dan kluster grafema akan jatuh kepada mod timbalan; watak baharu mewarisi gaya sel di sebelah kiri, dan gaya sebenar disebarkan selepas pengesahan pelayan. Ketimpangan hanya membatalkan janaan ramalan tersebut dan janaan kemudian; senario tanpa gema seperti kotak kata laluan tidak pernah disahkan; ramalan tidak dimatikan sebelum pengesahan (histeresis), dan apabila pengesahan lambat untuk tempoh panjang, garisan bawah digunakan sebagai penunjuk kelewatan. `StatusBanner` boleh mendar

## Butiran penilaian prestasi

${ ./bench/detail.md }
