# Pengkodean dan Penguraian Binari Ringan

`mpath-codec` menyediakan primitif pengkodean/penguraian berakhiran besar yang ditulis manual untuk protokol transport: integer berpanjang tetap, integer berpanjang variabel LEB128 kanonik, integer berpanjang variabel prefiks dua bit QUIC RFC 9000, serta `Reader` yang mendukung pemotongan tanpa salin.

Menggunakan trait `Encode` / `Decode` untuk mengintegrasikan tipe kustom, tanpa bergantung pada kerangka kerja serialisasi, dan tanpa alokasi buffer perantara.

## Penggunaan dan Antarmuka

```rust
//! Demonstrasi pengkodean/penguraian bolak-balik Writer/Reader dan integer berpanjang variabel QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Tulis integer berpanjang variabel LEB128 kanonik dan string
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Baca kembali tanpa salin dari buffer yang sama
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Integer berpanjang variabel prefiks dua bit QUIC RFC 9000
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` dan `Decode`

`Encode::encode(&self, w: &mut Writer)` menulis ke buffer pemanggil; `Decode::decode(&mut Reader)` membaca dari slice.

Sudah diimplementasikan untuk integer berpanjang tetap, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>`, dan tuple. String byte dan string memiliki prefiks panjang LEB128; `Option` ditandai dengan `0` / `1`; integer selalu berakhiran besar.

`decode_exact` menguraikan seluruh slice dan menolak byte sisa. Setelah fitur `bytes` diaktifkan, mendukung `Bytes` secara tambahan.

### `Writer` dan `Reader`

`Writer::new(&mut [u8])` menulis dari buffer tetap, di luar batas mengembalikan `BufferFull`; `position` / `rewind` untuk pengisian ulang atau penulisan ulang, `fill_u32_be` dapat mengisi panjang di posisi cadangan. `finish` mengembalikan slice yang telah ditulis.

`Reader::new(&[u8])` membaca tanpa salin. `take(n)` mengembalikan slice pinjam, `take_rest` mengambil bagian sisa, `array::<N>()` menyalin array berpanjang tetap, `skip` melangkah maju. `position` / `remaining` / `is_empty` untuk pemeriksaan batas.

### Integer Berpanjang Variabel

`varint::encoded_len` menghitung jumlah byte LEB128; `Writer::varint` dan `Reader::varint` untuk tulis/baca, penguraian menolak enkoding non-minimal.

`varint::encode_quic` / `decode_quic` menangani format prefiks panjang dua bit RFC 9000, `quic_len` mengembalikan jumlah byte yang dibutuhkan (1, 2, 4, atau 8), `QUIC_MAX` adalah nilai maksimum.

### Fungsi Pendukung

- `encode_vec` / `decode_vec`: pengkodean/penguraian vektor berprefiks tanpa batas jumlah; kapasitas penguraian dibatasi oleh sisa byte.
- `encode_slice` / `decode_vec_bounded`: skenario yang membutuhkan batas atas eksplisit, penguraian dibatasi oleh `max_len` dan sisa byte.
- `encode_to_vec`: menulis ke buffer yang dialokasikan baru, otomatis menggandakan saat `BufferFull`.
- `encode_u32_framed`: menulis `[panjang u32_be | beban]` dalam satu kali.
- `encode_vec_uninit`: menulis langsung ke kapasitas yang tidak terinisialisasi, menghindari pengosongan nol.
