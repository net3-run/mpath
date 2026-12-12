### Confronto end-to-end locale

Ambiente di valutazione: Apple M2 Max (12 core, 64 GiB), macOS aarch64; parità `0x325c8c49406cb3d4`.

#### Throughput del flusso

L'unità nella tabella è `MiB/s`; valori più alti indicano prestazioni migliori. Il fattore di moltiplicazione relativo è il risultato dell'implementazione corrente diviso per quello dell'implementazione di riferimento corrispondente:

| Implementazione  | stream | rispetto a mpath | rispetto a tcp | rispetto a quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latenza di andata e ritorno

L'unità nella tabella è `µs`; valori più bassi indicano prestazioni migliori:

| Implementazione  | P50 | P95 | rispetto a mpath P50 | rispetto a mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Comando per la riproduzione:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Dati originali: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Percorso interno hot path

Data della valutazione: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy e page pool

Nella tabella, l'unità di latenza è `ns` e quella di throughput è `GiB/s`.

| Percorso                    |   Latenza |  Throughput |
| ----------------------- | -----: | ----: |
| GRO zero-copy condiviso 44 segmenti    |  187.2 | 302.0 |
| GRO copia 44 segmenti          | 1590.4 |  35.6 |
| Page pool seal/open 1380 B   |  183.6 |   7.0 |
| Copia su heap seal/open 1380 B |  179.3 |   7.2 |

Il throughput di GRO è calcolato in base al numero di byte suddivisi o copiati, escludendo l'elaborazione successiva a livello di protocollo; i percorsi page pool e heap includono entrambi un'operazione completa di seal/open.

#### Timer wheel

Nella tabella, l'unità del tempo totale è `ns`; il tempo per sessione è calcolato come media suddivisa per il numero di sessioni.

| Numero di sessioni |    Tempo totale | Per sessione |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP e TCP

Nella tabella, l'unità di latenza è `µs` e quella di throughput è `MiB/s`.

| Benchmark                 |  Latenza |  Throughput |
| -------------------- | ----: | ----: |
| UDP 64×1380 trasmissione e ricezione batch | 352.0 | 239.3 |
| TCP andata e ritorno in loopback 1380 B  |  37.2 |  70.8 |

#### Metodo di valutazione

Il percorso di condivisione GRO suddivide in 44 segmenti solo i pacchetti sovraccarichi, mentre il percorso di copia replica lo stesso numero di byte; i percorsi page pool e heap eseguono entrambi un'operazione completa di seal/open su 1380 byte. Il benchmark UDP invia 64 datagrammi da 1380 byte per ogni ciclo e li riceve tutti; il benchmark TCP completa un'operazione di andata e ritorno sulla connessione in loopback; il timer wheel esegue una volta ciascuna operazione di upsert e scansione delle scadenze con 1, 64, 1024 e 10000 sessioni.

#### Riproduzione

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
