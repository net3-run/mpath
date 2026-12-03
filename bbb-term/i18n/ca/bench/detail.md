Temps d'avaluació: 2026-12-01; Apple M2 Max (12 nuclis, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Anàlisi VT

Unitats a la taula: `MiB/s`, a major, millor; l'entrada és un marc d'una pantalla de 200×60.

| Càrrega                                   | Rendiment |
| --------------------------- | -----: |
| SGR repetit                               |    1039.1 |
| ASCII pur                                 |     700.3 |
| ANSI/UTF-8 mixt                           |     673.0 |
| Desplaçament de pantalla                  |     507.5 |
| CJK pur                                   |     315.8 |
| CJK mixt                                  |     206.3 |
| ANSI/UTF-8 mixt (amb instantani retingut) |     662.9 |

### Diferències i renderització

Unitats a la taula: `µs`, a menor, millor.

| Operació                                                   | Mitjana |
| ------------------------ | ----: |
| Codificació de diferències                                 |   19.67 |
| Codificació de diferències (escritura a búfer reutilitzat) |   19.90 |
| Anada i tornada de diferències                             |   51.40 |
| Decodificació de diferències                               |   30.39 |
| Renderització ANSI                                         |   27.46 |
| Codificació de diferències d'una cel·la                    |   0.419 |
| Renderització ANSI d'una cel·la                            |   0.427 |
| Codificació de diferències de desplaçament                 |   1.383 |
| Renderització ANSI de desplaçament                         |   1.202 |

### Predicció i sincronització de l'estat

Unitat de predicció a la taula: `ns`; la resta, en `µs`.

| Referència                                     | Mitjana |
| ---------------------- | ----: |
| Predicció de tecles                            |    44.2 |
| Codificació de diferències de diccionari SSP   |   47.91 |
| Reassemblatge invers en fragments SSP de 280 B |   88.01 |

### Mètode d'avaluació

L'anàlisi VT alimenta repetidament marcs pregenerats de 200×60, cobrint ASCII pur, CJK, SGR i desplaçament de pantalla; les diferències i la renderització es mesuren en pantalla completa i en escriptura d'una cel·la; la predicció mesura la colocació en cua d'una tecla i l'eco local; els fragments SSP mesuren la compressió de 40 marcs i el reassemblatge invers de 280 bytes.

### Reproducció

```sh
cargo bench -p bbb-term --bench term_hotpath
```
