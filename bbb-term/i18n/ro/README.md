# Mașina de stări a terminalului, sincronizarea stării și predicția locală

`bbb-term` este un motor de terminal cu zero runtime și fără I/O extern, compus din analizor VT500/xterm/OSC, algoritm de diferențiere a ecranului, protocol de sincronizare a stării (SSP) și predicție adaptivă a tastelor, utilizând [autozstd](https://crates.io/crates/autozstd) și [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) pentru codificarea prin comprimare.

Serverul analizează ieșirea terminalului în stări de rețea și transmite doar instantanee diferențiale ale ecranului; clientul converge la o imagine coerentă chiar și în prezența pierderii de pachete, roaming sau rețele cu latență mare.

## Performanțe

${ ./bench/overview.md }

## Utilizare și interfață

```rust
//! Demonstrează `SspHost`, sincronizarea prin fragmente către `SspClient`, diferențierea ecranului și predicția locală a intrării.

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

  // Clientul pune tastele în coadă și efectuează imediat o predicție adaptivă de ecou pe stratul local de ecran
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Ecoul PTY de la distanță, ambalarea fragmentelor de stare SSP comprimate
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Clientul reasamblează fragmentele de stare și converge predicțiile locale confirmate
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

  // Codifică cadrele incrementale de stare și le redă local, apoi generează secvențe de control ANSI pentru a actualiza terminalul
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

### Analiza terminalului și rețeaua de ecran

- `VtParser::feed`: scanează segmente continue imprimabile ASCII și secvențe CSI / OSC / SGR / DECRQM / protocol de tastatură Kitty / `DECSCUSR` pentru stilul cursorului, actualizând `Screen`; gestionează setul de caractere DEC tab, modul de inserare `IRM`, poziții de tab personalizate, limitarea la margini pentru `CUU`/`CUD` în zona de derulare, precum și modurile `?5` inversat, `?1007` ecran alternativ, `?1048` salvarea cursorului etc.
- `Screen`: menține bufferul principal și de rezervă cu zona de derulare; fiecare celulă `Cell` este fixă la 8 octeți, culorile sunt stocate într-o `StyleTable` partajată pe ecran, un ecran de 200×60 ocupă aproximativ 96 KiB.
- Cluster de grafem: diacriticele compuse, `U+200D` ligatura zero-lățime, `U+FE0F` selectorul de variantă și steagurile de regiune rămân intacte în analiză, diferențiere și randare ANSI; liniile de text pur nu alocă memorie suplimentară.

### Diferențierea stării și randarea secvențelor de terminal

- `encode_diff_to_vec` / `decode_apply_diff`: codificare-decodificare a cadrelor incrementale pentru zonele murdare pe nivel de linie și indicatorii minimi de derulare.
- `render_ansi`: scrie direct în `Vec<u8>`, emițând doar poziționarea minimă a cursorului, comutarea culorilor, ștergerea locală și secvențele de repetare a caracterelor `REP`; inversarea `DECSCNM` și ecranul alternativ `?1007` se sincronizează cu terminalul extern la schimbarea modului.

### Protocolul de sincronizare a stării și predicția intrării

- `SspHost` / `SspClient`: oferă fereastră de agregare de 8 ms, fragmente de cadre cu retransmitere retrogradă pe viteză de linie, convergență prin confirmare și sincronizarea dimensiunii terminalului; în timpul ieșirii sincronizate `DEC 2026` se aggregatează cadrul întreg, iar după pierderea cadrului se retrimit cu prioritate de la instantaneul confirmat.
- `PredictionEngine`: suportă patru moduri: `Adaptive`, `Always`, `Never`, `Experimental`. Inserarea în linie și ștergerea cu backspace mută întregul text din spatele cursorului la dreapta sau stânga; liniile care conțin caractere late sau cluster-uri de grafeme se degradează la suprapunere; caracterele noi preiau stilul celulei din stânga, iar stilul real se propagează după confirmarea de la server. Neconcordanța invalidatează doar generația de predicție respectivă și cele ulterioare; în scenarii fără ecou (cum ar fi câmpurile de parolă), confirmarea nu se efectuează niciodată; înainte de confirmare, predicția nu se închide (histerez), iar la întârzieri prelungite se afișează un indicator de blocaj cu linie de subliniere. `StatusBanner` poate rendera benzi de avertizare pentru reconectare și rețea slabă.

## Detalii evaluare de performanțe

${ ./bench/detail.md }
