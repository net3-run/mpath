# Datapaketu apjaušana un demultiplexēšana, pamatojoties uz `ihash`

`mpath-obfs` nodrošina vairāku ceļu pārraidei vieglu plūsmas apjaušanu, etiķešu integritātes pārbaudi un sesiju maršrutēšanu kopīgā ostā ar sarežģītību `O(1)`. Kopā ar [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) to var tieši izmantot jebkura bezkopēšanas asinhronā kanāla ietīšanai.

Protokols piedāvā divus fiksētus galvenes formātus: `ihash` plūsmas apjaušanas režīmam tas ir 20 baiti (`wire_sid(8) | nonce(8) | tag(4)`), AEAD režīmiem (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) — 32 baiti (ar papildu 16 baitu autentifikācijas etiķeti). Abi atbalsta sesiju demultiplexēšanu kopīgā fiksētā ostā ar sarežģītību `O(1)`.

## Veiktspējas salīdzinājums

${ ./bench/overview.md }

## Izmantošana un saskarne

```rust
//! Demonstrē `ObfsKey` iepakojumu tiešajā atmiņā, sesiju identificēšanu ar sarežģītību `O(1)` un izpakojumu tiešajā atmiņā.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Apjauž skaidro tekstu tiešajā atmiņā un pirmajos 20 baitos ieraksta apjaušanas galveni un pārbaudes etiķeti.
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Kopīgās ostas atkārtotas izmantošanas modulis spēj ar sarežģītību `O(1)` iegūt sesijas identifikatoru, neuzglabājot pilnīgu sesijas stāvokli.
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Pārbauda etiķeti un tiešajā atmiņā atjauno skaidrā teksta šķēlumu.
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Pilno kodu skatiet [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` un kadru formāts

- `ObfsKey::from_uuid(uuid)`: no 16 baitu sesijas UUID iegūst sesijas maršrutēšanas ID, etiķetes sēklu un nejaušības sāli.
- `ObfsKey::peek_session_id(pkt)`: neatšifrējot slodzi, no 20 baitu galvenes atjauno `session_id()`.
- `seal_in_place` / `seal_into`: `ihash` režīmā ģenerē virziena atšķirīgu nonce, XOR atslēgu plūsmu un 32 bitu etiķeti; kad `ObfsMode` aktivizē AEAD, pieejami arī `seal_aead_in_place`, `seal_aead256_in_place` un `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: pārbauda sesijas ID un 32 bitu etiķeti, kā arī tiešajā atmiņā atceļ apjaušanu.
- `open_in_place_table`: iepriekš minētajai pārbaudei pievieno virziena bitu un vairāku nosūtītāju atkārtojumu tabulu; piemērots serverim, kuram jāizmanto viena tabula tam pašai sesijai dažādu ceļu pārpļušanas gadījumā.

### `ObfsLink` kanāla ietvēris

Ievieš [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) `AsyncLink<B>` saskarni:

- Saņemšanas un nosūtīšanas procesā visa apstrāde un pār
- `recv_meta_bytes` tieši `BytesMut` objektā izpako uz vietas; GRO segmenti koplieto vienu un to pašu saņemšanas atmiņu; `try_recv_mmsg` pēc validācijas uz vietas veic piegādi ar nulles kopēšanu, izmantojot `RxMeta::head` un `buf_idx`.
- Izmantojot `new_aead`, `new_aead256`, `new_aead256_shared` un `new_aegis`, var iespējot AES-128-GCM, virziena AES-256-GCM ar koplietotām kārtas atslēgām vai AEGIS-128L, un atbilstoši tiek nodrošinātas `open_aead_in_place`, `open_aead256_in_place` un `open_aegis_in_place`.
- Visi konstruktori pēc noklusējuma iespējo virziena pārbaudi un 2048 bitu slīdošo atkārtojumu logu; atkārtojumu tabula, sākot no 8 sūtītājiem, pieaug pēc vajadzības, aptverot servera daudzceļu un caurumu izurbšanas zondēšanas fanout. `without_replay_guard` izmanto, lai izslēgtu tikai tad, ja augšējais slānis jau veic līdzvērtīgu pārbaudi.
- Visi konstruktori ar `getrandom` katrai saitei piešķir neatkarīgu 23 bitu sūtītāja ID, lai vienas sesijas brāļu ceļi atkārtoti neizmantotu nonce; `with_tx_ctr` pārraksta tikai paketes secības numura zemākos 40 bitus, un izsīkuma gadījumā atgriež `mpath_link::Error::NonceExhausted`.
- Nodrošina zemākā līmeņa saites `send_many` un Linux GSO lielapjoma sūtīšanas iespēju caurlaidi.

## Veiktspējas novērtējuma detaļas

${ ./bench/detail.md }
