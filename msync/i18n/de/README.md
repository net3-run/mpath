# Inkrementelle Dateisynchronisation über mehrere Pfade

`msync` ist ein kommandozeilenbasiertes Werkzeug zur inkrementellen Synchronisation, das für hohe Latenzen, zufälligen Paketverlust und die Verteilung über netzwerkübergreifende Verzeichnisse optimiert ist. Es kann auch als eingebettete Bibliothek verwendet werden.

Es stellt über [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) einen Kontrollkanal her und startet auf der Remote-Seite automatisch den Empfänger. Anschließend werden über zwei öffentliche IP-Stacks und ein Overlay-Netzwerk vier Kanäle parallel für Hole Punching genutzt. Fehlt das Hole Punching, wird auf [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) mit aggregiertem Multi-TCP zurückgegriffen, wobei DPLPMTUD die Pfad-MTU adaptiv ermittelt.

Die Datenübertragung nutzt FastCDC zur Inhaltssegmentierung, Bereichs-Hashes zum Vergleich, inkrementelles Pushen ohne RTT sowie Zero-Copy-`Bytes`-Frame-Streams. Dabei wird `zstd` transparent und adaptiv an die tatsächliche Leitungsgeschwindigkeit angepasst. Der Verzeichnisindex besteht aus einer flachen, sortierten Tabelle sowie Präfix-Hashes. Große Dateien werden segmentiert, während BLAKE3-Root-Hashes und Segment-Hashes im selben Durchlauf beim Lesen der Festplatte berechnet werden.

## Leistungsvergleich

${ ./bench/overview.md }

## Installation

Sowohl der Client als auch der Remote-Empfänger müssen `msync` installiert haben. Ist es auf der Remote-Seite nicht installiert, gibt die Kommandozeile den Beendigungscode `127` sowie einen Installationshinweis zurück:

```bash
cargo install msync
```

Bei der reinen Integration als Bibliothek für asynchrone inkrementelle Synchronisation kann in `Cargo.toml` das Standardmerkmal `cli` deaktiviert werden (`default-features = false`).

## Verwendung

Die Syntax für Positionsparameter entspricht der gängiger Verzeichnissynchronisationstools. Nach dem erstmaligen Aufbau des Kontrollkanals über SSH erfolgen Hole Punching und parallele Übertragung automatisch:

```bash
# Lokales Verzeichnis auf die Remote-Seite pushen
msync -avz ./src user@host:/srv/assets

# Inkrementellen Plan anzeigen und Log- sowie temporäre Dateien ausschließen
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Von der Remote-Seite in das lokale Verzeichnis pullen
msync -avz user@host:/srv/assets ./dst
```

Im Direktverbindungsmodus lauscht der Remote-Teilnehmer auf mehreren UDP-Ports. Der Client benötigt lediglich eine Einstiegadresse; während der Handshake-Phase werden automatisch alle Ports hinzugefügt:

```bash
# Remote-Lauschen; :0 weist das System einen Port zu, der über mehrere Sitzungen hinweg beibehalten wird
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Pushen, Pullen oder bidirektionale Synchronisation
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# NAT-Typ des lokalen Rechners sowie Kandidatenadressen für IPv4/IPv6 und das Overlay-Netzwerk ermitteln
msync probe
msync probe --json
```

### Eingebettete Bibliothek

```rust
//! Beispiel für eine lokale Loopback-Pull-Synchronisation in einem Single-Thread-`hio`-Runtime-Umfeld mit `StandaloneSecretAuth`, `bind_listener`, `serve_conn` und `run_pull`.

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## Sicherheit

Im direkten UDP/TCP-Modus muss ein gemeinsamer Schlüssel angegeben werden (`--secret` oder `--secret-file`). Fehlt dieser, tritt `msync` direkt mit einem Fehlercode aus, ohne auf den integrierten Standardwert zurückzugreifen. Für lokale Tests kann `--insecure-dev-secret` verwendet werden. Wird in Bibliotheksaufrufen kein `SyncConfig::session_key` gesetzt, erscheint eine Warnung und der öffentliche Entwicklungsschlüssel wird verwendet. In Produktionsumgebungen muss ein Schlüssel zwingend explizit übergeben werden.

Die Datenübertragung wird mithilfe einer aus dem Sitzungsschlüssel abgeleiteten, richtungsgebundenen AES-256-GCM-Verschlüsselung geschützt. Jedes Paket wird überprüft und vor Replay-Angriffen geschützt. Manipulierte oder gefälschte Kontrollframes werden bereits während der Entschlüsselung abgelehnt. Schlüssel werden in `Debug`-Ausgaben maskiert und nach der Freigabe gelöscht.

Die Auflösung von Speicherpfaden richtet sich am Dateideskriptor des Synchronisationsstammverzeichnisses aus. Unter Linux wird bevorzugt `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` verwendet; auf anderen Unix-Systemen erfolgt schrittweise eine Prüfung mit `O_NOFOLLOW`, um das Ausnutzen von symbolischen Links zu verhindern. Zwischen der Prüfung und dem anschließenden Öffnen des Pfads besteht jedoch weiterhin ein Zeitfenster für gleichzeitige Austauschvorgänge. Um TOCTOU vollständig zu vermeiden, müssten Lese- und Schreibvorgänge auf der Festplatte vollständig auf relative Operationen anhand von Dateideskriptoren umgestellt werden. Dies ist ein zukünftiges Änderungsziel.

## Zustands-Cache

Im Unterverzeichnis `.msync/` des Synchronisationsstammverzeichnisses werden Segment-Indizes und die Synchronisationsbasis gespeichert, damit unveränderte Dateien übersprungen werden können. Die Zustandsdatei enthält einen 16-Byte-Prüf-Suffix. Nach dem Schreiben wird sie synchron auf die Festplatte geschrieben und das übergeordnete Verzeichnis aktualisiert. Bei einem Stromausfall oder einer abgeschnittenen Cache-Datei wird der Cache beim Laden verworfen und wie bei einer Erstsynchronisation neu aufgebaut.

Pro Verzeichnis ist jeweils nur eine Schreibsitzung zulässig. `.msync/state.lock` wird mittels `File::try_lock` reserviert; ein zweiter Schreiber löst direkt einen Fehler aus. Im Testmodus wird dieses Verzeichnis nicht erstellt.

## Parameter

### Allgemeine Parameter

- `-a`, `--archive`: Voreinstellung für die Archivsynchronisation; kompatibles Flag, das die rekursive Verzeichnisbehandlung aktiviert.
- `-r`, `--recursive`: Rekursives Scannen von Verzeichnissen (standardmäßig aktiviert).
- `-z`: Aktiviert die Voreinstellung für die `zstd`-Übertragungskompression.
- `-v`, `--verbose`: Detaillierte Übertragungsstatistiken ausgeben.
- `-q`, `--quiet`: Nicht fehlerbezogene Ausgaben unterdrücken.
- `-P`, `--progress`: Telemetriedaten zum Übertragungsfortschritt ausgeben.
- `-n`, `--dry-run`: Den Synchronisationsplan testen, ohne Dateien auf der Festplatte zu schreiben oder zu löschen.
- `--stall-timeout <SECS>`: Abbruch, wenn über die angegebene Sekundenanzahl keine inkrementellen Bytes eintreffen oder nichts auf die Festplatte geschrieben wird (Standard: `60`, `0` deaktiviert).
- `--exclude <PATTERN>`: Pfade anhand eines Platzhaltermusters ausschließen; mehrfach angegeben.
- `--subdir <PATH>`: Den Synchronisationsbereich auf ein relatives Unterverzeichnis beschränken.
- `--no-gitignore`: `.gitignore` nicht auslesen.
- `--ignore-file <PATH>`: Eine benutzerdefinierte Datei mit Ignorierregeln angeben.
- `--delete`: Löschvorgänge auf die Gegenseite synchronisieren.
- `--conflict <POLICY>`: Konfliktbeilegung; wählbar sind `newest` (Standard) oder `keep-both`.
- `--watch`: Dateisystemänderungen kontinuierlich überwachen und inkrementell synchronisieren.

### Übertragung und Verbindung

- `-p`, `--ssh-port <PORT>`: SSH-Verbindungsport überschreiben.
- `-i`, `--identity <KEY_PATH>`: SSH-Privatschlüssel angeben; mehrfach angegeben.
- `--remote-bin <BIN>`: Pfad zum auf der Remote-Seite ausgeführten `msync` (Standard: `msync`).
- `--strict-host-key <POLICY>`: Strategie für SSH-Hostschlüssel; wählbar sind `accept-new` (Standard), `strict` oder `insecure`.
- `--tcp-only`: Hole Punching über UDP überspringen und nach Koordination über SSH [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) mit aggregiertem Multi-TCP aktivieren.
- `--ports <N>`: Anzahl der parallelen UDP-Ports für die Aggregation, Bereich `1..=8`, Standard: `4`.
- `--tcp-conns <N>`: Anzahl der parallelen TCP-Verbindungen beim TCP-Fallback oder bei `--tcp-only`, Bereich `1..=6`, Standard: `3`; alle verwenden denselben zufällig zugewiesenen Listener-Port.
- `--workers <N>`: Anzahl der Rechenthreads; `0` bedeutet automatische Zuweisung.
- `--no-pin`: CPU-Core-Bindung (Affinität) deaktivieren.
- `--cc <MODE>`: Modus für die Staukontrolle, wählbar sind `highspeed` (Standard), `smooth` und `balanced`.
- `--compress <LEVEL>`: `zstd`-Stufe, wählbar sind `auto` (Standard), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` und `high`.

### Authentifizierung und Ausgabe

- `--secret <TEXT>`: Gemeinsamer Schlüssel für den Direktmodus.
- `--secret-ro`: Authentifizierung mit Lesezugriff.
- `--secret-file <PATH>`: Gemeinsamen Schlüssel aus einer Datei lesen.
- `--insecure-dev-secret`: Eingebaute Entwicklungsschlüssel zulassen, nur für lokale Tests.
- `--json`: Übertragungstelemetrie im JSON-Format ausgeben.
- `-V`, `--version`: Versionsinformationen anzeigen.

### Unterbefehle

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Verzeichnis überwachen; `--once` entspricht `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Verzeichnis oder einzelne Datei hochladen.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: In ein lokales Verzeichnis herunterladen.
- `sync <LOCAL_DIR> <PEER>`: Bidirektionale Synchronisierung.
- `probe`: Profil des lokalen NAT und der Schnittstellen ausgeben, optional in Kombination mit `--json`.

## Detaillierte Leistungsbewertung

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Einzelner Criterion-Mikrobenchmark (macOS arm64): 64 MiB gemischte Last, ein Durchlauf mit FastCDC + BLAKE3, ca. 966 MiB/s; Einfügen von 100.000 flachen Indizeinträgen, ca. 21,1 ms (4,7 Mio. Einträge/s).

${ ./bench/detail.md }
