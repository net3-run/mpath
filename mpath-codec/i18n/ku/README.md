# Kodkirin û Şifrokirina Bînarî ya Sivik

`mpath-codec` ji bo protokola veguhastinê hêmanên kodkirin û şifrokirinê yên mezin-serok ên bi destê nivîsînî peyda dike: hejmarên bi dirêjî sabît, hejmarên LEB128 yên bi dirêjî guherbar, hejmarên bi pêşbûna du-bitî yên RFC 9000 QUIC, û `Reader` ku parçeyan bê kopyakirina sifir bikar tîne.

Bi taybetmendiyên `Encode` / `Decode` re, cureyên xwerû têne girêdan; ne ser bi çarçoveya rêzkirinê ye û ne jî buferên navîn tên belavkirin.

## Bikaranîn û Rûber

```rust
//! Nîşandana kodkirin û şifrokirina bi veger a Writer/Reader û hejmarên bi dirêjî guherbar yên QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Hejmarên LEB128 yên bi dirêjî guherbar û rêzik lê nivîse
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Ji heman buferê bi bixwendina bê kopyakirina sifir xwendin
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Hejmarên bi dirêjî guherbar yên pêşbûna du-bitî li RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` û `Decode`

`Encode::encode(&self, w: &mut Writer)` li bufera bixwenderê dinivîse; `Decode::decode(&mut Reader)` ji parçeyekê dixwîne.

Ji bo hejmarên bi dirêjî sabît, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` û cotkar hatine amadekirin. Dirêjîya LEB128 li ber rêzik û rêzên baytan tê xêzkirin; `Option` bi `0` / `1` tê nîşandan; hejmar her dem bi rêza mezin-serok in.

`decode_exact` tevahiya parçeyê şifro dike û baytên paşîn red dike. Dema taybetmendiya `bytes` were çalak kirin, piştgiriya zêde ji bo `Bytes` heye.

### `Writer` û `Reader`

`Writer::new(&mut [u8])` ji buferekî ve bi dirêjî sabît dinivîse, derbaskirina sînorê dîvê ji `BufferFull` vedigere; `position` / `rewind` ji bo dorpêçkirin an nûve nivîsîn tê bikaranîn, `fill_u32_be` dikare dirêjî li cihê pûçkirî binivîse. `finish` parçeya hatî nivîsîn vedigere.

`Reader::new(&[u8])` bi bixwendina bê kopyakirina sifir dixwîne. `take(n)` parçeya bêhêz vedigere, `take_rest` beşa mayî digire, `array::<N>()` rêzeka bi dirêjî sabît kopî dike, `skip` pêş ve diçe. `position` / `remaining` / `is_empty` ji bo texmînkirina sînoran tê bikaranîn.

### Hejmarên Bi Dirêjî Guherbar

`varint::encoded_len` hejmara baytan LEB128 diyar dike; `Writer::varint` û `Reader::varint` dinivîsin û dixwînin, şifrokirin kodkirina ne kurttirîn red dike.

`varint::encode_quic` / `decode_quic` forma pêşbûna du-bitî a dirêjî li RFC 9000 der bar dikin, `quic_len` hejmara baytan pêwîst vedigere (1, 2, 4 an 8), `QUIC_MAX` ji bo nirxa herî mezin e.

### Fonksiyonên Alîkar

- `encode_vec` / `decode_vec`: kodkirin û şifrokirina vektor bi pêşbûn bê sînora hejmarê; kapasîteya şifrokirinê bi baytên mayî ve girêdayî ye.
- `encode_slice` / `decode_vec_bounded`: ji bo senaryoyên ku sînoreke berbiçav hewaz e, şifrokirin bi heman demê bi `max_len` û baytên mayî ve girêdayî ye.
- `encode_to_vec`: li buferek nû vebelavkirî dinivîse, dema `BufferFull` were dîtin, xweser du qat dike.
- `encode_u32_framed`: wek `[u32_be dirêjî | bar]` bi cariyekê dinivîse.
- `encode_vec_uninit`: raster li kapasîteya ne-amadekirî dinivîse, ji valakirina bi sifirê derbas dibe.
