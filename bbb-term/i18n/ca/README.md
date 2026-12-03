# Màquina d'estats del terminal, sincronització d'estat i predicció local

`bbb-term` és un motor de terminal sense entorn d'execució ni E/S externa, format per un analitzador VT500/xterm/OSC, un algorisme de diferències de pantalla, un protocol de sincronització d'estat (SSP) i un sistema de predicció adaptativa de pulsacions de tecles. Utilitza [autozstd](https://crates.io/crates/autozstd) i [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) per a la compressió i la codificació.

El servidor analitza la sortida del terminal per convertir-la en un estat de graella i només transmet instantànies diferencials de la pantalla; el client pot convergir cap a una imatge coherent fins i tot en xarxes amb pèrdua de paquets, itinerància o latència elevada.

## Rendiment

${ ./bench/overview.md }

## Ús i interfícies

```rust
//! Demostració de `SspHost`, de la sincronització per fragments amb `SspClient`, de les diferències de pantalla i de la predicció local de l'entrada.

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

  // El client posa les pulsacions de tecles a la cua i aplica immediatament una predicció adaptativa de l'eco a la capa de la imatge local
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // El PTY remot fa l'eco dels caràcters i empaqueta fragments d'estat comprimits amb SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // El client torna a muntar els fragments d'estat i reconcilia les prediccions locals confirmades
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

  // Codifica fotogrames d'estat incrementals, els reprodueix localment i genera seqüències de control ANSI per actualitzar el terminal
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

### Anàlisi del terminal i graella de pantalla

- `VtParser::feed`: escaneja segments ASCII imprimibles consecutius i seqüències CSI / OSC / SGR / DECRQM / protocol de teclat Kitty / `DECSCUSR` d'estil de cursor, i actualitza `Screen`; gestiona el joc de caràcters de dibuix de línies DEC, el mode d'inserció `IRM`, els tabuladors personalitzats, la restricció de `CUU`/`CUD` dins dels límits de l'àrea de desplaçament i modes com ara `?5` de vídeo invers, `?1007` de desplaçament alternatiu i `?1048` de desar el cursor.
- `Screen`: manté els búfers principal i alternatiu i l'àrea de desplaçament; cada `Cell` té una mida fixa de 8 bytes, els colors s'emmagatzemen en una `StyleTable` compartida per pantalla i una pantalla de 200×60 ocupa aproximadament 96 KiB.
- Clústers de grafemes: els signes diacrítics combinants, l'unió d'amplada zero `U+200D`, el selector de variant `U+FE0F` i les banderes regionals es mantenen íntegres durant l'anàlisi, el càlcul de diferències i la renderització ANSI; les línies de text pla no requereixen cap assignació de memòria addicional.

### Diferències d'estat i renderització de seqüències del terminal

- `encode_diff_to_vec` / `decode_apply_diff`: codificació i descodificació de fotogrames incrementals amb regions modificades a nivell de línia i indicis mínims de desplaçament.
- `render_ansi`: escriu directament a `Vec<u8>` i només genera el posicionament mínim del cursor, els canvis de color, els esborrats parcials i les seqüències `REP` de repetició de caràcters; el vídeo invers `DECSCNM` i el desplaçament alternatiu `?1007` se sincronitzen amb el terminal extern quan canvien els modes.

### Protocol de sincronització d'estat i predicció d'entrada

- `SspHost` / `SspClient`: ofereixen una finestra de combinació de 8 ms, fragmentació de fotogrames amb retransmissions i retrocés adaptat a la velocitat de línia, convergència de confirmacions i sincronització de la mida del terminal; durant la sortida sincronitzada `DEC 2026`, s'agrega el fotograma sencer i, si es perd un fotograma, es prioritza la retransmissió a partir d'una instantània confirmada.
- `PredictionEngine`: admet quatre modes: `Adaptive`, `Always`, `Never` i `Experimental`. Les insercions i el retrocés dins d'una línia desplacen tot el text posterior al cursor cap a la dreta o cap a l'esquerra; les línies que contenen caràcters amplis o clústers de grafemes passen a utilitzar sobreescriptura. Els caràcters nous hereten l'estil de la cel·la de l'esquerra i l'estil real es propaga després de la confirmació del servidor. Una discrepància només invalida la generació de predicció corresponent i les posteriors; les prediccions mai no es confirmen en escenaris sense eco, com els camps de contrasenya. La predicció no es desactiva abans de la confirmació (histèresi) i, si no es confirma durant molt de temps, s'assenyala l'encallament amb un subratllat. `StatusBanner` pot renderitzar avisos de reconnexió i de xarxa feble.

## Detalls de l'avaluació del rendiment

${ ./bench/detail.md }
