### Lokaler Loopback

Loopback-Verbindungen weisen keine Netzwerklatenz und keinen Paketverlust auf und eignen sich zur Beobachtung von Protokoll-, Hash- und Festplatten-Overhead. Die Testmaschine ist ein Apple M2 Max (12 Kerne, 64 GiB) mit macOS 27.0.1; `msync` wird über `serve` und `sync` mit vier UDP-Ports im Loopback-Betrieb ausgeführt, während `rsync 3.5.2` eine lokale Verzeichniskopie durchführt. Jede Gruppe wird fünfmal alternierend ausgeführt, wobei der Medianwert genommen wird. Vor und nach der Übertragung wird eine vollständige SHA-256-Prüfung durchgeführt, und Debug-Logs werden deaktiviert.

Bei inkrementellen `rsync`-Synchronisationen werden `--no-whole-file --modify-window=-1` verwendet, um zu verhindern, dass Änderungen im Subsekundenbereich aufgrund der standardmäßigen zeitlichen Granularität von einer Sekunde übersehen werden. `rsync` verwendet `--delete`, während `msync` `--no-gitignore` einsetzt, um mit `rsync` hinsichtlich des vollständigen Verzeichnisinhalts übereinzustimmen.

Vollständige Synchronisation:

| Szenario           | Anzahl der Dateien | Datenvolumen | msync | rsync -a | Zeitverhältnis |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Gemischte Last, eine Datei | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Kleine Dateien | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Quellcode-Repository | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| crate-Quellcode | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Spitzen-Speicherbedarf:

| Szenario           | msync | rsync |
| :------------- | ------: | ------: |
| Gemischte Last, eine Datei | 568 MiB | 9.2 MiB |
| Kleine Dateien | 26 MiB | 9.3 MiB |
| Quellcode-Repository | 74 MiB | 10 MiB |
| crate-Quellcode | 85 MiB | 23 MiB |

Inkrementelle Synchronisation, bei der 4 KiB der größten Datei überschrieben werden; im Szenario mit einer einzelnen Datei werden zusätzlich 1 MiB überschrieben:

| Szenario           | Änderungsgröße | msync | rsync -a | Zeitverhältnis |
| :------------- | ------------: | ------: | -------: | -----: |
| Gemischte Last, eine Datei | 1 MiB + 4 KiB | 1131 ms | 927 ms | 0.82x |
| Quellcode-Repository | 4 KiB | 78 ms | 129 ms | 1.65x |
| crate-Quellcode | 4 KiB | 72 ms | 199 ms | 2.76x |

Im Szenario der vollständigen Synchronisation einer einzelnen Datei beträgt die stabile Übertragungsgröße von `msync` etwa 539 MiB, während `rsync` die ursprünglichen 1153 MiB überträgt. Komprimierbarer Text wird nach der Komprimierung mit zstd erheblich verkleinert, während unkomprimierbare Zufallsblöcke nahezu ihre ursprüngliche Größe beibehalten. In inkrementellen Szenarien überträgt `msync` lediglich 24 bis 62 KiB an Block-Hashes und geänderten Blöcken; die übrigen Blöcke werden aus den vorhandenen lokalen Dateien wiederverwendet.

Da die Loopback-Bandbreite ausreichend ist und die Latenz nahezu null beträgt, ist die lokale inkrementelle Wiederaufbauzeit von `rsync` bereits schnell genug; daher ist `msync` bei inkrementellen Synchronisationen einer einzelnen Datei langsamer als `rsync`. Bei öffentlichen Netzwerkverbindungen ist der Engpass bei inkrementellen Synchronisationen die Hin- und Rücklaufzeit (Round-Trip Time) und nicht die lokale Festplatte. In diesem Fall sind die blockweise Übertragung und die lokale Wiederverwendung von `msync` vorteilhafter, siehe die realen öffentlichen Netzwerkdaten im vorherigen Abschnitt.

Der Spitzen-Speicherbedarf von `msync` ist höher als der von `rsync` und resultiert hauptsächlich aus dem Empfangspage-Pool von `hio` sowie dem In-Flight-Fenster von `mpath`. Derzeit wird der Speicher entsprechend der Spitzenwerte reserviert; künftig kann er basierend auf der Pfad-MTU und den in Übertragung befindlichen Bytes reduziert werden.

Reproduktion:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
