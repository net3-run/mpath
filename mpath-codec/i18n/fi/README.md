# Kevyt binäärin koodaus- ja purkuperusoperaatiot

`mpath-codec` tarjoaa siirtoprotokollalle käsin kirjoitetut big-endian-merkinnän koodaus- ja purkuperusoperaatiot: kiinteänpituuden kokonaisluvut, normaali LEB128-muuttuvanpituuden kokonaisluvut, RFC 9000 -määrittelyn mukaiset QUIC-kahden bitin etuliitteiset muuttuvanpituuden kokonaisluvut sekä nollakopiointileikkausten tukeva `Reader`.

Omia tyypejä liitetään `Encode`- ja `Decode`-traittien kautta ilman serialisointikehikön riippuvuutta ja ilman välisijaintien varaamista.

## Käyttö ja rajapinta

```rust
//! Esimerkki Writer/Reader-koodaus- ja purkuvaihdosta sekä QUIC-muuttuvanpituuden kokonaisluvuista.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Kirjoitetaan normaali LEB128-muuttuvanpituuden kokonaisluku ja merkkijono
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Luetaan takaisin samasta buferista nollakopiointina
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC-kahden bitin etuliitteinen muuttuvanpituuden kokonaisluku
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` ja `Decode`

`Encode::encode(&self, w: &mut Writer)` kirjoittaa kutsujan buferiin; `Decode::decode(&mut Reader)` lukee leikkauksesta.

Implementoitu kiinteänpituuden kokonaisluville, `bool`-tyypille, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` ja binääritupleille. Binaaritykmäärät ja merkkijonot etu LEB128-pituudella; `Option` merkittyy `0` / `1`; kokonaisluvut aina big-endian-merkinnässä.

`decode_exact` purkaa koko leikkauksen ja hylkää jälkeiset tavut. Kun `bytes`-ominaisuus on käytössä, tuetaan lisäksi `Bytes`-tyyppiä.

### `Writer` ja `Reader`

`Writer::new(&mut [u8])` kirjoittaa kiinteästä buferista, ylivuodossa palauttaa `BufferFull`; `position` / `rewind` taustakirjoitusta tai uudelleenkirjoitusta varten, `fill_u32_be` täyttää varatun paikan pituuden. `finish` palauttaa kirjoitetun leikkauksen.

`Reader::new(&[u8])` lukee nollakopiointina. `take(n)` palauttaa lainatun leikkauksen, `take_rest` ottaa jäljellä olevan osan, `array::<N>()` kopioi kiinteänpituuden taulun, `skip` siirtyy eteenpäin. `position` / `remaining` / `is_empty` rajapalautusten määrittelyyn.

### Muuttuvanpituuden kokonaisluvut

`varint::encoded_len` laskee LEB128-tavujen määrän; `Writer::varint` ja `Reader::varint` kirjoittavat ja lukevat, purku hylkää ei-lyhyimmän koodauksen.

`varint::encode_quic` / `decode_quic` käsittelee RFC 9000 -kahden bitin pituuden etuliitekoodin, `quic_len` palauttaa vaadittavan tavumäärän (1, 2, 4 tai 8), `QUIC_MAX` on maksimiarvo.

### Apufunktiot

- `encode_vec` / `decode_vec`: etuliitteinen vektorin koodaus ja purku ilman määrärajoitusta; purkukapasiteetti rajoittuu jäljellä oleviin tavuihin.
- `encode_slice` / `decode_vec_bounded`: tilanteet, joissa tarvitaan eksplisiittinen yläraja; purkua rajoittavat sekä `max_len` että jäljellä olevat tavut.
- `encode_to_vec`: kirjoittaa uudelle varatulle buferille, `BufferFull`-tilanteessa koko koojastetaan automaattisesti.
- `encode_u32_framed`: kirjoittaa kerralla muotoon `[u32_be pituus | kuorma]`.
- `encode_vec_uninit`: kirjoittaa suoraan alustamattomaan kapasiteettiin, välttää nollauksen.
