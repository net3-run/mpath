# Stato del terminale, sincronizzazione dello stato e anticipazione locale

`bbb-term` è un motore terminale a runtime zero e senza I/O esterno, composto da un parser VT500/xterm/OSC, un algoritmo di differenziazione dello schermo, un protocollo di sincronizzazione dello stato (SSP) e un'anticipazione adattiva dei tasti; la compressione e la codifica sono affidate a [autozstd](https://crates.io/crates/autozstd) e [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

Il server analizza l'output del terminale in uno stato a griglia e trasmette solo snapshot differenziali dello schermo; il client converge su una schermata coerente anche in presenza di perdite di pacchetti, roaming o reti ad alta latenza.

## Prestazioni

${ ./bench/overview.md }

## Utilizzo e interfacce

```rust
//! Dimostra `SspHost`, la sincronizzazione a frammenti verso `SspClient`, la differenziazione dello schermo e l'anticipazione locale degli input.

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

  // Il client mette in coda i tasti e genera immediatamente un'anteprima adattiva sullo strato di rendering locale
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // La PTY remota restituisce i caratteri e imballa i frammenti di stato SSP compressi
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Il client riassembla i frammenti di stato e converge le previsioni locali confermate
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

  // Codifica i frame di stato incrementali e li riproduce in locale, quindi genera sequenze di controllo ANSI per aggiornare il terminale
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

### Analisi del terminale e griglia dello schermo

- `VtParser::feed`: scandisce le sezioni stampabili ASCII continue e le sequenze CSI / OSC / SGR / DECRQM / protocollo tastiera Kitty / `DECSCUSR` per aggiornare `Screen`; gestisce l'insieme di caratteri DEC, la modalità di inserimento `IRM`, i fermi di tabulazione personalizzati, il clamp dei limiti `CUU`/`CUD` all'interno delle aree di scorrimento, nonché le modalità `?5` video inverso, `?1007` schermo alternativo e `?1048` salvataggio cursore.
- `Screen`: mantiene i buffer primario e secondario e le aree di scorrimento; ogni `Cell` è fissata a 8 byte, i colori sono archiviati in una `StyleTable` condivisa a livello di schermo; uno schermo 200×60 occupa circa 96 KiB.
- Cluster di grafemi: i segni diacritici combinanti, `U+200D` (legame zero larghezza), `U+FE0F` (selettore di variante) e le bandiere regionali restano intatti durante l'analisi, il calcolo della differenza e il rendering ANSI; le righe di testo puro non allocano memoria aggiuntiva.

### Differenze di stato e rendering delle sequenze di terminale

- `encode_diff_to_vec` / `decode_apply_diff`: codifica e decodifica di frame incrementali con aree sporche a livello di riga e suggerimenti di scorrimento minimi.
- `render_ansi`: scrive direttamente in `Vec<u8>`, emettendo solo la posizionamento minimo del cursore, il cambio colore, l'eliminazione locale e le sequenze di ripetizione `REP`; `DECSCNM` video inverso e `?1007` schermo alternativo vengono sincronizzati sul terminale esterno al cambio di modalità.

### Protocollo di sincronizzazione dello stato e anticipazione degli input

- `SspHost` / `SspClient`: finestra di aggregazione di 8 ms, ritrasmissione con backoff alla velocità della linea per i frammenti dei frame, convergenza dei riconoscimenti e sincronizzazione della dimensione del terminale; durante l'output di sincronizzazione `DEC 2026` si aggregano frame interi e, dopo una perdita di frame, si dà priorità alla ritrasmissione da snapshot confermati.
- `PredictionEngine`: supporta quattro modalità: `Adaptive`, `Always`, `Never` ed `Experimental`. L'inserimento inline e il backspace spostano l'intero testo a destra o a sinistra rispetto al cursore; nelle righe contenenti caratteri ampi o cluster di grafemi il comportamento degenera in sovrascrittura; i nuovi caratteri ereditano lo stile della cella a sinistra e lo stile reale viene propagato solo dopo la conferma del server. Un errore di corrispondenza invalida solo quella generazione di previsione e le generazioni successive; le scene senza eco come le caselle di password non vengono mai confermate; prima della conferma la previsione non viene interrotta (isteresi) e, in caso di mancata conferma prolungata, una sottolineatura segnala il blocco. `StatusBanner` può rendere visibili banner di riconnessione e rete debole.

## Dettagli delle valutazioni delle prestazioni

${ ./bench/detail.md }
