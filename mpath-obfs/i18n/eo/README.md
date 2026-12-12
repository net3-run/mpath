# Paketa kaosoado kaj demulteksendado bazita sur `ihash`

`mpath-obfs` provizas malpezan fluan kaosoadon por plurvoja transsendo, kontrolon de la integreco de etikedoj kaj `O(1)`-kunsidan rutadon per komuna haveno; kun [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ĝi rekte envolvas ajnan nulkopian asinkronan ligilon.

La protokolo ofertas du fiksitajn kapon: la `ihash`-flukaosoada reĝimo estas 20 baitoj (`wire_sid(8) | nonce(8) | tag(4)`), kaj la AEAD-reĝimoj (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) estas 32 baitoj (kun aldonaj 16 baitoj da aŭtentika etikedo); ambaŭ subtenas `O(1)`-kunsidan demulteksendadon sub komuna fiksa haveno.

## Komparo de rendimentoj

${ ./bench/overview.md }

## Uzado kaj interfacoj

```rust
//! Montras surlokan pakadon per `ObfsKey`, `O(1)`-kunsidan identigon kaj surlokan malpakadon.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Kaosuu la klaran tekston surloke kaj skribu la kaosoan kapon kaj kontrolan etikedon en la unuajn 20 baitojn.
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // La komunhavena demulteksendilo povas `O(1)`-elteni la kunsidan identigilon sen teni la tutan kunsidan staton.
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Kontrolu la etikedon kaj surloke restarigu la klaran tekstan tranĉaĵon.
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

La kompleta kodo troviĝas ĉe [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` kaj kadra formato

- `ObfsKey::from_uuid(uuid)`: derivas la kunsidan rutad-ID-on, etikedan semon kaj hazardan salon el 16-bajta kunsida UUID.
- `ObfsKey::peek_session_id(pkt)`: restarigas `session_id()` el la 20-bajta kapo sen malkripti la ŝarĝon.
- `seal_in_place` / `seal_into`: en la `ihash`-reĝimo generas direkto-distingajn nonce-ojn, XOR-ŝlosilfluon kaj 32-bitan etikedon; kiam `ObfsMode` aktivigas AEAD, oni ankaŭ provizas `seal_aead_in_place`, `seal_aead256_in_place` kaj `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: kontrolas la kunsidan ID-on kaj la 32-bitan etikedon kaj surloke forigas la kaosoĵon.
- `open_in_place_table`: aldonas al la supra kontrolaro direkto-biton kaj plursendantan repeltabelon, taŭgan por ke servilo reuzu unu tabelon por la vagantaj vojoj de sama kunsido.

### `ObfsLink`-ligila envolvaĵo

Realigas la `AsyncLink<B>`-trajton de [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- La send-ricev-procezoj estas surloke farataj kaj kontrolataj en `OwnedBuf` redonita de la vokanto, sen kroma alokado de stakaj buferoj.
- `recv_meta_bytes` surloke malpakas rekte sur `BytesMut`; GRO-segmentoj komunas la saman ricevmemoron; `try_recv_mmsg` post surloka verifiko liveras senmove per `RxMeta::head` kaj `buf_idx`.
- Per `new_aead`, `new_aead256`, `new_aead256_shared` kaj `new_aegis` oni povas aktivigi AES-128-GCM, direkcan AES-256-GCM kun kundividitaj rondaj ŝlosiloj aŭ AEGIS-128L, kaj respektive disponeblas `open_aead_in_place`, `open_aead256_in_place` kaj `open_aegis_in_place`.
- Ĉiuj konstruiloj defaŭlte aktivigas direktaĵan kontrolon kaj glitan repeladan fenestron de 2048 bitoj; la repelada tabelo kreskas laŭbezone ekde 8 sendantoj, kovrante la multvojan komunikadon kaj la esploran dissendadon de truado ĉe la servilo. Oni uzu `without_replay_guard` por malŝalti ĝin nur se la supera tavolo jam faris samvaloran kontrolon.
- Ĉiuj konstruiloj asignas per `getrandom` al ĉiu ligilo sendependan 23-bitan sendantan identigilon, tiel ke frataj vojoj en la sama sesio ne reuzas nonce; `with_tx_ctr` nur superskribas la malsuprajn 40 bitojn de la paka sinsekva numero, kaj kiam tiuj elĉerpiĝas, ĝi redonas `mpath_link::Error::NonceExhausted`.
- Ĝi trapasigas la kapablojn de `send_many` kaj de Linux GSO por amasa sendado de la suba ligilo.

## Detaloj de la rendimentaj testoj

${ ./bench/detail.md }
