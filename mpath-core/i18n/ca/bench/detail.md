Data de l'avaluació: 2026-12-01; Apple M2 Max (12 nuclis, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latència del pla de dades

Unitat a la taula: `ns`, més petit, millor; el bucle de 1k paquets mitjançat per paquet.

| Referència                                               |     Mitjana |
| ------------------------ | ----------: |
| Codificació i decodificació del capçal de trama de dades |        60.8 |
| Codificació i decodificació de la trama ACK              |       104.0 |
| Bucle de 1k paquets, enviament i rebuda (per paquet)     |     1,067.6 |
| 1 MiB, reagrupament desordenat de 4 vies                 |   139,725.3 |
| Recuperació SACK, 4 vies, 5% de pèrdua                   | 1,610,945.6 |

### Rendiment del pla de dades

Unitat a la taula: `GiB/s`, més gran, millor.

| Referència                                               | Rendiment |
| ------------------------ | ----: |
| Codificació i decodificació del capçal de trama de dades |     19.93 |
| 1 MiB, reagrupament desordenat de 4 vies                 |      6.99 |
| Recuperació SACK, 4 vies, 5% de pèrdua                   |      0.75 |

El bucle de 1k paquets és de 0.94 Mpps.

### Mètode d'avaluació

Cada referència s'escalfa independentment durant 3 segons i s'adquireixen 100 mostres per calcular la mitjana. La codificació i decodificació del capçal de trama i de l'ACK utilitza una càrrega de 1300 bytes; la recuperació de 4 vies fixa un 5% de pèrdua i 1.3 MB totals; el reagrupament desordenat utilitza un missatge de 1 MiB, amb cada bloc arribant en desordre.

### Reproducció

```sh
cargo bench -p mpath-core --bench core_hotpath
```
