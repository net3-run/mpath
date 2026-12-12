# Paketien häivyttäminen ja demultipleksaus `ihash`-mekanismin avulla

`mpath-obfs` tarjoaa monipolutransmissiolle kevyen virtahäivytyksen, tunnisteiden eheyden tarkistuksen sekä jaettujen porttien `O(1)`-istuntoreitityksen. Yhdessä [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) -moduulin kanssa se voi suoraan kääriä minkä tahansa nollakopiointia käyttävän asynkronisen linkin.

Protokolla tarjoaa kaksi kiinteää pakettipäätä: `ihash`-virtahäivytyksessä ne ovat 20 tavua (`wire_sid(8) | nonce(8) | tag(4)`), ja AEAD-tilassa (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 tavua (sisältäen lisäksi 16 tavun todennustunnisteen). Molemmissa tuetaan `O(1)`-istuntojen demultipleksausta jaetun kiinteän portin kautta.

## Suorituskykyvertailu

${ ./bench/overview.md }

## Käyttö ja rajapinnat

```rust
//! Esittelee `ObfsKey`-avaimen paketoinnin paikan päällä, `O(1)`-istuntotunnistuksen sekä purkamisen paikan päällä.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Häivyttää selkokoodin paikan päällä ja kirjoittaa ensimmäisiin 20 tavuun häivytyksen pääotsikon sekä tarkistustunnisteen.
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Jaetun portin multipleksoija pystyy poimimaan istuntotunnisteen O(1)-ajassa ilman, että sen tarvitsee säilyttää koko istuntotilaa.
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Tarkistaa tunnisteen ja palauttaa selkokoodin viipaleen paikan päällä.
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Koko koodi löytyy osoitteesta [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` ja kehysmuoto

- `ObfsKey::from_uuid(uuid)`: johtaa 16-tavuisesta istunnon UUID:stä istuntoreitityksen ID:n, tunnisteen siemen ja satunnaisluku-suolan.
- `ObfsKey::peek_session_id(pkt)`: palauttaa `session_id()`-tunnisteen 20-tavuisesta pakettipäähästä ilman, että sisältöä purketaan.
- `seal_in_place` / `seal_into`: `ihash`-tilassa tuottaa suunnan mukaan erotellun nonce-arvon, XOR-avainvirran ja 32-bittisen tunnisteen. Kun `ObfsMode` käyttää AEAD:ta, tarjolla ovat lisäksi `seal_aead_in_place`, `seal_aead256_in_place` ja `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: tarkistavat istuntotunnisteen ja 32-bittisen tunnisteen sekä poistavat häivytyksen paikan päällä.
- `open_in_place_table`: lisää edellä mainittuihin tarkistuksiin suunnabitin ja useiden lähettäjien uusintalähetystaulukon. Soveltuu palvelimelle, joka käyttää samaa taulukkoa saman istunnon roaming-reiteille.

### `ObfsLink`-linkinkääre

Toteuttaa [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) -moduulin `AsyncLink<B>`-raitipiirron:

- Lähetys- ja vastaanottotoiminnot suoritetaan ja tarkistetaan kutsujan luovuttamassa `OwnedBuf`-puskurissa ilman ylimääräistä pinon puskuriallokointia.
- `recv_meta_bytes` purkaa tiedot suoraan `BytesMut`-puskurissa paikan päällä, ja GRO-jakojen vastaanottomuisti jaetaan. `try_recv_mmsg` tarkistaa tiedot paikan päällä ja toimittaa ne nollakopioinnilla `RxMeta::head`- ja `buf_idx`-kenttien avulla.
- `new_aead`, `new_aead256`, `new_aead256_shared` ja `new_aegis` mahdollistavat AES-128-GCM:n, jaetun kiertoavaimen suunnallisen AES-256-GCM:n tai AEGIS-128L:n käytön. Niitä vastaavat `open_aead_in_place`, `open_aead256_in_place` ja `open_aegis_in_place`.
- Kaikki konstruktorit ottavat oletusarvoisesti käyttöön suunnantarkistuksen ja 2048-bittisen liukuvan uusintalähetysikkunan. Uusintalähetystaulukko kasvaa tarpeen mukaan kahdeksan lähettäjästä alkaen ja kattaa palvelimen monipolut sekä hole-punching-tutkinnan fanituksen. `without_replay_guard` poistaa tarkistuksen vain, jos ylemmässä kerroksessa on jo tehty vastaava tarkistus.
- Kaikki konstruktorit määrittävät `getrandom`-toiminnolla jokaiselle linkille erillisen 23-bittisen lähettäjä-ID:n, jotta saman istunnon rinnakkaiset reitit eivät käytä samaa nonce-arvoa. `with_tx_ctr` korvaa vain alimmat 40 bittiä paketin järjestyksessä; kun arvo loppuu, palautetaan `mpath_link::Error::NonceExhausted`.
- Alustason linkin `send_many`- ja Linuxin GSO-massalähetysominaisuudet välittyvät läpi.

## Suorituskykytestien yksityiskohdat

${ ./bench/detail.md }
