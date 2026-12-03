# Plattformübergreifender Multipfad-Terminal für schwache Netze

`bbb` ist ein plattformübergreifender interaktiver Terminal- und Einzeiler-Befehlsausführungsdienst für schwache Netze. Es nutzt [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) für die SSH-Kontrollplaneinrichtung und leitet automatisch die Remotesitzung ein, führt über [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) gleichzeitig UDP-Punching-Versuche über vier Kanäle – öffentliches IPv4/IPv6, Overlay-Netz und LAN – sowie gemeinsame TCP-Aggregation durch und stellt über [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) Zustandsynchronisation, Cursorstil-Durchgabe und lokale Tastatur-Vorhersage bereit.

Alle Sitzungen teilen sich denselben Hintergrund-Daemon-Portpool. Nach einem Wechsel zwischen Wi-Fi und Mobilfunk oder einem vorübergehenden Netzausfall wird automatisch neu gepuncht und die ursprüngliche Sitzung wiederhergestellt, ohne das Remoteterminal zu beenden oder `tmux` neu zu laden.

## Leistungsvergleich

${ ./bench/overview.md }

## Installation

Auf beiden Enden `bbb` gleichzeitig ausführen. Nach dem Build in diesem Repository kann die Verteilung gemäß `~/.config/action` konfiguriert werden, oder es wird direkt lokal kompiliert:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Verwendung

Die Syntax für interaktive Anmelde- und Einzeiler-Befehle entspricht der von `ssh`; bei TTY- und Remotebefehlen wird gemäß den SSH-Konventionen automatisch ein PTY zugewiesen oder übersprungen.

```bash
# Interaktive Anmeldung am Remoteterminal
bbb user@host

# Remote-Einzeiler-Befehl ausführen (kein PTY)
bbb user@host ls -la

# PTY-Zuweisung erzwingen, um ein interaktives Remote-Programm zu starten
bbb -t user@host tmux attach

# Direkte Verbindung zu bekanntem Daemon-Port und Sitzungs-UUID ohne SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Remotedaemon neu starten (nach dem Upgrade des Remote-bbb ausführen)
bbb --restart user@host

# Nur den lokalen Daemon neu starten
bbb --restart

# Status der lokalen bbb-Prozesse, Verbindungen und Punching prüfen
bbb --status

# Zustand der Remotemaschine mitprüfen (einmalige Snapshot-Abholung über SSH)
bbb --status user@host

# Maschinell lesbare Ausgabe
bbb --status --json
```

Weicht das Einrichtungsprotokoll zwischen Client und Remote-`bbb` ab, wird in der Einrichtungsphase direkt eine Versionsinkonsistenz gemeldet – es erfolgt keine stillschweigende Degradierung. Nach dem Upgrade der Binärdateien auf beiden Seiten `bbb --restart user@host` verwenden, damit der Remotedaemon auf die neue Binärdatei umgestellt wird; der Neustart beendet alle auf diesem Daemon laufenden Sitzungen.

### Kommandozeilenparameter

- `-t`, `--tty`: Pseudo-Terminal auch dann zuweisen, wenn ein Remote-Befehl angegeben ist.
- `-T`, `--no-tty`: Pseudo-Terminal-Zuweisung deaktivieren; nicht mit `-t` kombinierbar.
- `-p`, `--port <PORT>`: Remoten SSH-Port überschreiben.
- `-i`, `--identity <PATH>`: Pfad zum SSH-Privatschlüssel angeben.
- `--ssh-host-key <POLICY>`: SSH-Hostschlüsselrichtlinie, wählbar `strict`, `accept-new` (Standard), `no`.
- `--remote-bin <BIN>`: Name der über SSH gestarteten `bbb`-Executable auf der Remoteseite, Standard `bbb`.
- `--predict <MODE>`: Lokale Echo-Vorhersage, wählbar `always` (Standard), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Anzahl der pro Adressfamilie parallel gebundenen UDP-Ports, Bereich `1..=8`, Standard `4`.
- `--tcp-only`: UDP-Punching deaktivieren und direkt den gemeinsamen TCP-Kanal verwenden.
- `--timeout <SEC>`: Sekunden ohne Heartbeat und ohne Datenpakete, nach denen das PTY der Remotesitzung freigegeben wird; Standard `86400`, `0` = nie freigeben.
- `--daemon-idle <SEC>`: Sekunden, nach denen der Daemon bei null aktiven Sitzungen beendet und den Socket entfernt; Standard `60`, `0` = permanent.
- `--sock <PATH>`: Unix-Socket-Pfad des lokalen User-Level-Daemons überschreiben.
- `--restart`: User-Level-Daemon neu starten; mit `[user@]host` über SSH auf diesem Host neu starten, ohne Angabe lokal neu starten.
- `--direct <ADDR>`: Direkt mit dem UDP/TCP-Endpunkt des laufenden Daemons verbinden, ohne SSH.
- `--uuid <HEX>`: 32-stelliger hexadezimaler Sitzungsschlüssel, zusammen mit `--direct` zu verwenden.
- `--status`: Status des lokalen Daemons und der Sitzungen ausgeben; mit `[user@]host` auch den Remotestatus ausgeben.
- `--json`: Ergebnisse von `--status` oder `--ls` als JSON ausgeben.
- `--daemon`: Explizit im Hintergrund-Shared-Port-Daemon-Modus starten.
- `--serve-session`: `MPCTL1`-Frame-Einrichtung über Stdin/Stdout ausführen und eine einzelne Sitzung dem User-Level-Daemon übergeben.
- `--ls`: Aktive Sitzungen im lokalen User-Level-Daemon auflisten.
- `--attach <ID>`: PTY einer aktiven lokalen Sitzung erneut verbinden und ab Frame 0 das Vollbild synchronisieren; im TTY `Ctrl-^ d` zum Beibehalten der Remotesitzung und Loslösen, `Ctrl-^ .` zum Trennen.
- `--kill <ID>`: Aktive Sitzung mit der angegebenen 32-stelligen hexadezimalen Sitzungs-ID beenden.

### Statusabfrage

`bbb --status` liest versionierte Snapshots, die jeder Prozess in sein Laufzeitverzeichnis schreibt (Standard: `<socket 目录>/bbb-stat/<pid>.stat>`), die einmal pro Sekunde aktualisiert werden und nach Prozessende oder 30 Sekunden ohne Kontakt aufgeräumt werden. Folglich:

- `--status` tauscht keine zusätzlichen IPC-Nachrichten mit dem Daemon aus, es besteht also keine Protokollversionskopplung;
- Der Status ist auch bei einem gehängten Daemon oder vor der Netzwerk-Wiederherstellung lesbar;
- Die Snapshot-Größe ist fest begrenzt, die Pfadliste umfasst maximal 32 Einträge und wächst nicht linear mit der Anzahl der Pfade.

Die Ausgabe gliedert sich in drei Abschnitte: `daemon` listet lauschende Ports, Sitzungszahl und Idle-Beendigungsstrategie; `client` listet Gegenstelle, Sitzungsdauer, Phase, RTT/Paketverlust, kumulierten Versand/Empfang und Pfadzahl; `paths` listet pro Slot Lane-Typ, Status, RTT, Paketverlust, Fenster, in-Flight, kumulierten Versand/Empfang sowie lokale/ferne Adresse. Im Terminal wird je nach Status farbig angezeigt, außerhalb eines Terminals oder mit `--json` wird Klartext bzw. JSON ausgegeben.

### Wiederherstellung bei schwacher Netzwerkverbindung

Die Wiederherstellung ist standardmäßig aktiviert und erfordert keine Konfiguration. Bereits nach 600 ms Client-Schweigen wird eine Trennung festgestellt; die Wiederherstellung erfolgt in folgender Reihenfolge:

1. Neu-Punching mit der zuletzt bekannten Kandidatenadresse (UDP, 2,5 s Budget);
2. Gleichzeitig direkte Verbindung zum gemeinsamen TCP-Port der Gegenstelle; der zuerst erfolgreiche Versuch gewinnt;
3. Scheitern beide, wird über SSH neu eingerichtet: den Remote-`--serve-session` starten, die aktuellen Punching-Profile austauschen, der Server puncht neu zur neuen Clientadresse und fügt die neue Leitung live in dieselbe mpath-Sitzung ein (UUID unverändert, Remote-PTY und Stream-Zustand bleiben erhalten).

Als Grundlage für die Trennungserkennung dient der vom Client empfangene Datenstrom. Um Fehleinschätzungen inaktiver Sitzungen zu vermeiden, sendet der Daemon im Leerlauf einmal pro Sekunde erzwungenermaßen einen Zustandssynchronisierungs- (PTY) oder 2-Byte-Heartbeat (exec) und antwortet sofort auf jedes Client-Heartbeat. Erst bei tatsächlichem beidseitigem Stilleinsatz wird die Wiederherstellung eingeleitet. Schritt 3 nutzt die normale ausgehende SSH-TCP-Verbindung zur erneuten Kandidatenadresse-Verhandlung; der Server behandelt `CreateSession` für dieselbe UUID idempotent – es wird nur neu gepuncht, die Sitzung wird nicht neu aufgebaut. Das Gesamtbudget einer Wiederherstellung beträgt 60 s; bei Fehlschlagen wird mit 2/3/5/8/10 s Backoff wiederholt.

Ist die Serversitzung nicht mehr vorhanden (z. B. nach Ablauf des Remote-`--timeout` oder einem Daemon-Neustart), führt die Neueinrichtung zu einer neuen Sitzung; das `conv_id` der alten Leitung stimmt nicht mehr überein und die Wiederherstellung schlägt fehl. In diesem Fall `bbb --restart user@host` zum Aufräumen und anschließenden Neukonnektieren verwenden.

Diagnose-Schalter (im Normalbetrieb nicht setzen): `BBB_ROAM_TEST_SEC=<Sekunden>` erzwingt eine Wiederherstellung, wenn die Sitzung die angegebene Sekundenanzahl erreicht hat; `BBB_ROAM_TEST_SSH_ONLY=1` überspringt die ersten beiden Schritte und nutzt nur die SSH-Neueinrichtung.

### Daemon und Sicherheit

- Nach Normalisierung des Socket-Verzeichnisses werden Eigentümer und `0700`-Rechte geprüft; der Socket selbst hat `0600`-Rechte.
- Vor dem ersten Paket werden Clients mit abweichender UID über `SO_PEERCRED` (Linux) / `getpeereid` (macOS) abgefangen.
- Der Daemon übernimmt nur verwaiste Sockets, deren Kommandozeilen-`--sock`-Pfad exakt dem eigenen entspricht und deren Gegenstelle beendet hat oder nicht mehr antwortet.
- Auf Linux wird `pidfd_open` + `pidfd_send_signal` verwendet, auf anderen Unix-Systemen erfolgt im Hintergrund eine erneute Identitätsprüfung – dadurch wird die durch PID-Wiederverwendung entstehende TOCTOU-Lücke geschlossen.
- PTY-Eingabe, exec-stdin (Unix) und die Ausgabequeue des Daemons haben jeweils ein 4-MiB-Backpressure-Limit, um Blockaden oder ein Überlasten des Gesamtsystems zu vermeiden.

## Details der Leistungsbewertung

${ ./bench/detail.md }
