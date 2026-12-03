# Pengkodan & Penterjemahan Binari Ringan

`mpath-codec` menyediakan primitif pengkodan dan penterjemahan big-endian yang ditulis tangan untuk protokol penghantaran: integer panjang tetap, integer panjang pembolehubah LEB128 standard, integer panjang pembolehubah pra-pembiayaan dua bit RFC 9000 QUIC, serta `Reader` yang menyokong potongan tanpa salinan.

Integrasikan jenis kustom melalui ciri `Encode` / `Decode`, tanpa bergantung pada kerangka pensirian, dan juga tidak mengagihkan penimbuf antara.

## Penggunaan dan Antara Muka

```rust
//! Demonstrasi pengkodan & penterjemahan bolak-balik Writer/Reader dan integer panjang pembolehubah QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Tulis integer panjang pembolehubah LEB128 standard dan string
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Baca semula dari penimbuf yang sama tanpa salinan
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Integer panjang pembolehubah pra-pembiayaan dua bit RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` dan `Decode`

`Encode::encode(&self, w: &mut Writer)` menulis ke penimbuf pihak panggil; `Decode::decode(&mut Reader)` membaca dari potongan.

Sudah dilaksanakan untuk integer panjang tetap, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` dan tuple dua unsur. Rantaian byte dan string didahului panjang LEB128; `Option` ditanda dengan `0` / `1`; integer sentiasa big-endian.

`decode_exact` menterjemahkan seluruh potongan dan menolak byte susulan. Setelah ciri `bytes` didayakan, sokongan tambahan untuk `Bytes` disediakan.

### `Writer` dan `Reader`

`Writer::new(&mut [u8])` menulis dari penimbuf tetap, melampaui had akan mengembalikkan `BufferFull`; `position` / `rewind` untuk mengisi semula atau menulis semula, `fill_u32_be` boleh melengkapkan penulisan panjang di kedudukan tereservasi. `finish` mengembalikkan potongan yang telah ditulis.

`Reader::new(&[u8])` membaca tanpa salinan. `take(n)` mengembalikkan potongan pinjaman, `take_rest` mengambil baki, `array::<N>()` menyalin array panjang tetap, `skip` melangkau ke hadapan. `position` / `remaining` / `is_empty` untuk penghakiman had.

### Integer Panjang Pembolehubah

`varint::encoded_len` mengira bilangan byte LEB128; `Writer::varint` dan `Reader::varint` untuk menulis dan membaca, penterjemahan menolak kod yang bukan paling ringkas.

`varint::encode_quic` / `decode_quic` mengendalikan format pra-pembiayaan panjang dua bit RFC 9000, `quic_len` mengembalikkan bilangan byte yang diperlukan (1, 2, 4 atau 8), `QUIC_MAX` ialah nilai maksimum.

### Fungsi Pembantu

- `encode_vec` / `decode_vec`: pengkodan dan penterjemahan vektor berpra-pembiayaan tanpa had kuantiti; keupayaan penterjemahan terikat oleh byte baki.
- `encode_slice` / `decode_vec_bounded`: senario yang memerlukan had eksplisit, penterjemahan terikat secara serentak oleh `max_len` dan byte baki.
- `encode_to_vec`: menulis ke penimbuf baharu yang diagihkan, apabila menemui `BufferFull` akan menggandakan saiz secara automatik.
- `encode_u32_framed`: menulis sekali dalam format `[panjang u32_be | muatan]`.
- `encode_vec_uninit`: menulis terus pada keupayaan yang belum dipermulakan, mengelakkan penyusunan semula kepada sifar.
