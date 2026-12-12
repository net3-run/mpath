# Offuscamento e demultiplexing dei pacchetti basati su `ihash`

`mpath-obfs` fornisce un offuscamento leggero dei flussi, una verifica dell'integrità dei tag e un routing delle sessioni a `O(1)` su porte condivise per il trasporto multipath; abbinato a [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), può incapsulare direttamente qualsiasi collegamento asincrono zero-copy.

Il protocollo offre due formati fissi per l'intestazione: il modo di offuscamento del flusso `ihash` occupa 20 byte (`wire_sid(8) | nonce(8) | tag(4)`), mentre il modo AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) ne occupa 32 (con in più un tag di autenticazione di 16 byte); entrambi supportano il demultiplexing delle sessioni a `O(1)` su porte fisse condivise.

## Confronto delle prestazioni

${ ./bench/overview.md }

## Utilizzo e interfacce

```rust
//! Esempio di incapsulamento in-place di `ObfsKey`, identificazione delle sessioni a `O(1)` e decapsulamento in-place.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Offusca in-place il testo in chiaro e scrive l'intestazione offuscata e il tag di verifica nei primi 20 byte
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Il demultiplexer su porta condivisa può estrarre l'identificatore della sessione a `O(1)` senza mantenere lo stato completo della sessione
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Verifica il tag e ripristina in-place lo slice del testo in chiaro
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Il codice completo è disponibile in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` e formato dei frame

- `ObfsKey::from_uuid(uuid)`: deriva l'ID di routing della sessione, il seed del tag e il salt per il numero casuale da un UUID di sessione a 16 byte.
- `ObfsKey::peek_session_id(pkt)`: recupera `session_id()` dall'intestazione a 20 byte senza decifrare il payload.
- `seal_in_place` / `seal_into`: in modalità `ihash` generano un nonce differenziato per direzione, un flusso di chiave XOR e un tag a 32 bit; quando `ObfsMode` attiva AEAD, sono disponibili anche `seal_aead_in_place`, `seal_aead256_in_place` e `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: verificano l'ID della sessione e il tag a 32 bit, quindi rimuovono l'offuscamento in-place.
- `open_in_place_table`: oltre alle verifiche precedenti, aggiunge il bit di direzione e una tabella di replay per più mittenti, adatta al server per riutilizzare una singola tabella per i percorsi di roaming della stessa sessione.

### Wrapper di collegamento `ObfsLink`

Implementa il trait `AsyncLink<B>` di [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Le operazioni di ricezione e invio vengono eseguite e verificate in-place all'interno di un `OwnedBuf` restituito dal chiamante, senza allocare buffer aggiuntivi sullo heap.
- `recv_meta_bytes` decapsula direttamente in-place su un `BytesMut`, consentendo ai segmenti GRO di condividere la stessa memoria di ricezione; `try_recv_mmsg` verifica in-place e consegna i dati tramite `RxMeta::head` e `buf_idx` senza spostamenti.
- I costruttori `new_aead`, `new_aead256`, `new_aead256_shared` e `new_aegis` consentono di abilitare AES-128-GCM, AES-256-GCM direzionale con chiavi di round condivise oppure AEGIS-128L; corrispondentemente sono forniti `open_aead_in_place`, `open_aead256_in_place` e `open_aegis_in_place`.
- Tutti i costruttori abilitano di default la verifica della direzionalità e una finestra di replay scorrevole a 2048 bit; la tabella di replay cresce su richiesta a partire da 8 sender, coprendo il fan-out multipath e le sonde di hole punching lato server. Disattivarla con `without_replay_guard` solo se il livello superiore effettua già una verifica equivalente.
- Tutti i costruttori assegnano tramite `getrandom` un ID sender indipendente a 23 bit per ciascun collegamento, impedendo che i percorsi fratelli della stessa sessione riutilizzino lo stesso nonce; `with_tx_ctr` sovrascrive solo i 40 bit meno significativi del contatore di pacchetto e, in caso di esaurimento, restituisce `mpath_link::Error::NonceExhausted`.
- Trasmette in trasparenza le capacità di invio batch `send_many` del collegamento sottostante e di GSO Linux.

## Dettagli della valutazione delle prestazioni

${ ./bench/detail.md }
