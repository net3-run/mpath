Testzeit: 2026-12-01; Apple M2 Max (12 Kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 Byte

Einheit für Latenz in der Tabelle: `ns`, für Durchsatz: `MiB/s`.

| Algorithmus              |  Latenz |   Durchsatz |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 Byte

Einheit für Latenz in der Tabelle: `ns`, für Durchsatz: `MiB/s`.

| Algorithmus              |  Latenz |   Durchsatz |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 Byte

Einheit für Latenz in der Tabelle: `ns`, für Durchsatz: `MiB/s`.

| Algorithmus              |  Latenz |    Durchsatz |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Testmethode

Bei jeder Iteration wird auf demselben Puffer vor Ort seal und dann open ausgeführt, wobei die Klartextlänge überprüft wird. `ihash obfs` führt lediglich Verschleierung und Integritätsprüfung durch; `AES-128-GCM` nutzt eine eigenständige `aes-gcm`-Implementierung; `obfs + AEAD-128` und `obfs + AEGIS-128L` kombinieren den Verschleierungskopf mit dem entsprechenden AEAD. Die Replay-Tabelle von AEGIS wird zwischen den Stichproben wiederverwendet, der Zähler wird in jeder Runde inkrementiert.

### Reproduktion

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
