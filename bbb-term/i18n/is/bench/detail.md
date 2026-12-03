Mælingartími: 2026-12-01; Apple M2 Max (12 kjarnar, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT-greining

Einingir í töflu: `MiB/s`, stærri er betri; inntak er alltaf ein rása fyrir 200×60 skjá.

| Álag                                       | Gegnumstreyming |
| --------------------------- | -----: |
| Endurtekin SGR                             |          1039.1 |
| Hreinn ASCII                               |           700.3 |
| Blandaður ANSI/UTF-8                       |           673.0 |
| Rúllandi skjáuppgjöf                       |           507.5 |
| Hreinn CJK                                 |           315.8 |
| CJK blandað                                |           206.3 |
| Blandaður ANSI/UTF-8 (gagnakvarði haldinn) |           662.9 |

### Munur og skýring

Einingir í töflu: `µs`, minni er betri.

| Aðgerð                                  | Meðaltal |
| ------------------------ | ----: |
| Munakóðun                               |    19.67 |
| Munakóðun (skrifa í endurnýtt biðminni) |    19.90 |
| Munur fram og til baka                  |    51.40 |
| Munaaðkóðun                             |    30.39 |
| ANSI skýring                            |    27.46 |
| Ein reitur munakóðun                    |    0.419 |
| Ein reitur ANSI skýring                 |    0.427 |
| Rúllandi munakóðun                      |    1.383 |
| Rúllandi ANSI skýring                   |    1.202 |

### Spá og stöðusamhæfing

Spáeining í töflu er `ns`; aðrar einingar eru `µs`.

| Tilmæl                                | Meðaltal |
| ---------------------- | ----: |
| Lyklaspár                             |     44.2 |
| SSP orðabók munakóðun                 |    47.91 |
| SSP flís endurgerð í öfugri röð 280 B |    88.01 |

### Mælingaraðferð

Í VT-greiningu eru frumframleiddar 200×60 rásir endurtekið innmætt, felið í sér hreinnn ASCII, CJK, SGR og rúllandi skjáuppgjöf; munur og skýring eru mæld fyrir fullt skjá og endurbæting á einum reiti; spár mældar fyrir einu lykli í biðrað og staðbundnu endurkalli; SSP flís mældar fyrir þjöppun 40 rása og endurgerð 280 bæta í öfugri röð.

### Endurgreining

```sh
cargo bench -p bbb-term --bench term_hotpath
```
