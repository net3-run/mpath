# Terminal-Zustandsmaschine, Zustands-Synchronisation und lokale Vorhersage

`bbb-term` ist eine Terminal-Engine ohne Laufzeitabhängigkeiten und ohne externe I/O, bestehend aus einem VT500/xterm/OSC-Parser, einem Screen-Differenzalgorithmus, dem SSP-Zustandssynchronisationsprotokoll und adaptiver Tastenvorhersage. Die Komprimierung erfolgt über [autozstd](https://crates.io/crates/autozstd) und [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

Der Server analysiert die Terminalausgabe in Gitterzustände und überträgt ausschließlich Screen-Differenzsnapshots. Der Client konvergiert selbst bei Paketverlust, Roaming oder hoher Netzwerklatenz zu einem konsistenten Bild.

## Leistung

${ ./bench/overview.md }

## Verwendung und Schnittstelle

```rust
//! Demo: `SspHost`, Chunk-Synchronisation zu `SspClient`, Screen-Differenz und lokale Eingabevorhersage.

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

  // Client stellt Tastendrücke in eine Warteschlange und führt sofort eine adaptive Vorhersage-Echoanzeige auf der lokalen Bildschirmebene durch
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Die Remote-PTY echoet Zeichen und paketiert SSP-komprimierte Zustandschunke
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Client stellt Zustandschunke zusammen und konvergiert bestätigte lokale Vorhersagen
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

  // Inkrementelle Zustandsframes kodieren und lokal abspielen, dann ANSI-Steuersequenzen zur Terminalaktualisierung generieren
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

### Terminal-Parser und Bildschirggitter

- `VtParser::feed`: Scannt ASCII-Kontinuum-Drucksequenzen sowie CSI-/OSC-/SGR-/DECRQM-/Kitty-Tastaturprotokoll-/`DECSCUSR`-Cursorstil-Sequenzen und aktualisiert `Screen`; verarbeitet DEC-Tabulatorzeichensätze, `IRM`-Einfügemodus, benutzerdefinierte Tabulatorpositionen, das Einengen von `CUU`/`CUD`-Grenzen innerhalb der Scrollzone sowie Modi wie `?5` Invertierung, `?1007` alternative Bildschirmansicht und `?1048` Cursor-Speichern.
- `Screen`: verwaltet Haupt- und Reservepuffer sowie die Scrollzone; jede `Cell` ist fest 8 Byte groß, Farben werden in eine bildschirmweite geteilte `StyleTable` abgelegt, ein 200×60-Bildschirm belegt ca. 96 KiB.
- Graphem-Cluster: Kompositdiakritika, `U+200D` Nullbreitenverbinder, `U+FE0F` Variantenauwahl und Flaggen-Emojis bleiben bei Analyse, Differenzberechnung und ANSI-Rendering intakt; reine Textzeilen benötigen keine zusätzliche Speicherallokation.

### Zustandsdifferenz und Terminalsequenz-Rendering

- `encode_diff_to_vec` / `decode_apply_diff`: Kodierung und Dekodierung inkrementeller Frames für zeilenweise Dirty-Zonen und minimale Scrollhinweise.
- `render_ansi`: Schreibt direkt in `Vec<u8>`, gibt ausschließlich minimale Cursor-Positionierung, Farbwechsel, lokale Löschbefehle und `REP`-Wiederholungssequenzen aus; `DECSCNM` Invertierung und `?1007` alternative Bildschirmansicht werden bei Moduswechsel in das externe Terminal synchronisiert.

### Zustandssynchronisationsprotokoll und Eingabevorhersage

- `SspHost` / `SspClient`: Bietet ein 8-ms-Verschmelzungsfenster, Frame-Chunk-Neusendungen mit Line-Speed-Backoff, Bestätigungs-Konvergenz und Terminal-Größensynchronisation; während der `DEC 2026` Synchronausgabe werden ganze Frames aggregiert, nach Frame-Verlust wird bevorzugt aus bestätigten Snapshots neu gesendet.
- `PredictionEngine`: Unterstützt die vier Modi `Adaptive`, `Always`, `Never` und `Experimental`. Zeilenweises Einfügen und Backspace verschieben den gesamten Text nach dem Cursor nach rechts bzw. links; Zeilen mit breiten Zeichen oder Graphem-Clustern degradieren in Überschreibmodus; neue Zeichen erben den Stil der linken Zelle, der tatsächliche Stil wird erst nach Serverbestätigung propagiert. Diskrepanzen erlassen nur die betreffende Vorhersage-Generation und spätere Generationen; Szenarien ohne Echo wie Passwortfelder werden niemals bestätigt; die Vorhersage wird vor der Bestätigung nicht deaktiviert (Hysterese), bei längerer Nichtbestätigung signalisiert ein Unterstrich eine Verzögerung. `StatusBanner` kann Hinweisbalken für Reconnexion und schwache Netzverbindung rendern.

## Leistungsbenchmark-Details

${ ./bench/detail.md }
