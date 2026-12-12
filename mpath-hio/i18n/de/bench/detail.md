### Lokaler End-to-End-Vergleich

Testumgebung: Apple M2 Max (12 Kerne, 64 GiB), macOS aarch64; Parität `0x325c8c49406cb3d4`.

#### Stream-Durchsatz

Einheit in der Tabelle: `MiB/s`, je höher der Wert, desto besser. Das relative Verhältnis entspricht der aktuellen Implementierung geteilt durch die jeweilige Basisimplementierung:

| Implementierung  | stream | relativ zu mpath | relativ zu tcp | relativ zu quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Round-Trip-Latenz

Einheit in der Tabelle: `µs`, je niedriger der Wert, desto besser:

| Implementierung  | P50 | P95 | relativ zu mpath P50 | relativ zu mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Befehle zur Reproduktion:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Rohdaten: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Interne Hot-Path

Testzeitpunkt: 2026-12-01; Apple M2 Max (12 Kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-Copy und Seitenpool

Einheit der Latenz in der Tabelle: `ns`, Einheit des Durchsatzes: `GiB/s`.

| Pfad                    |   Latenz |  Durchsatz |
| ----------------------- | -----: | ----: |
| Gemeinsamer GRO-Zero-Copy, 44 Segmente    |  187.2 | 302.0 |
| GRO-Kopie, 44 Segmente          | 1590.4 |  35.6 |
| Seitenpool seal/open, 1380 B   |  183.6 |   7.0 |
| Heap-Kopie seal/open, 1380 B |  179.3 |   7.2 |

Der GRO-Durchsatz wird anhand der geschnittenen oder kopierten Byteanzahl berechnet und schließt die nachfolgende Protokollverarbeitung nicht ein; sowohl der Seitenpool- als auch der Heap-Pfad enthalten jeweils einen vollständigen seal/open-Vorgang.

#### Zeitgesteuerte Runde

Einheit der Gesamtlaufzeit in der Tabelle: `ns`; die Laufzeit pro Sitzung wird gleichmäßig auf die Anzahl der Sitzungen verteilt.

| Anzahl der Sitzungen |    Gesamtlaufzeit | pro Sitzung |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP und TCP

Einheit der Latenz in der Tabelle: `µs`, Einheit des Durchsatzes: `MiB/s`.

| Basiswert                 |  Latenz |  Durchsatz |
| -------------------- | ----: | ----: |
| UDP 64×1380, Stapel-Sendee/empfang | 352.0 | 239.3 |
| TCP-Loopback-Round-Trip, 1380 B  |  37.2 |  70.8 |

#### Testmethoden

Der gemeinsame GRO-Pfad schneidet lediglich ein Paket mit 44 Segmenten, während der Kopierpfad dieselbe Byteanzahl kopiert; sowohl der Seitenpool- als auch der Heap-Pfad führen jeweils einen vollständigen seal/open-Vorgang für 1380 Bytes durch. Der UDP-Basiswert sendet in jeder Runde 64 Datagramme mit je 1380 Bytes und empfängt sie alle wieder; der TCP-Basiswert führt einen Round-Trip über eine Loopback-Verbindung durch; die zeitgesteuerte Runde führt bei 1, 64, 1024 bzw. 10000 Sitzungen jeweils einen upsert- und einen Ablauf-Scan durch.

#### Reproduktion

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
