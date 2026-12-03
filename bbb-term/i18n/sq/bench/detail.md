Koha e vlerësimit: 2026-12-01; Apple M2 Max (12 bërthama, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Analiza VT

Në tabelë njësia është `MiB/s`, sa më e madhe aq më mirë; hyrjet janë të gjitha nga një kuadër i ekranit 200×60.

| Ngarkesa                                      | Kapaciteti i përpunimit |
| --------------------------- | -----: |
| SGR e përsëritur                              |                  1039.1 |
| ASCII i pastër                                |                   700.3 |
| ANSI/UTF-8 i përzier                          |                   673.0 |
| Rrotullim i ekranit                           |                   507.5 |
| CJK i pastër                                  |                   315.8 |
| CJK i përzier                                 |                   206.3 |
| ANSI/UTF-8 i përzier (me snapshot të mbajtur) |                   662.9 |

### Diferencat dhe renderimi

Në tabelë njësia është `µs`, sa më e vogël aq më mirë.

| Veprimi                                                  | Mesatarja |
| ------------------------ | ----: |
| Kodimi i diferencave                                     |     19.67 |
| Kodimi i diferencave (me shkrim në buffer të ripërdorur) |     19.90 |
| Vajtje-ardhje e diferencave                              |     51.40 |
| Dekodimi i diferencave                                   |     30.39 |
| Renderimi ANSI                                           |     27.46 |
| Kodimi i diferencave për një qelizë të vetme             |     0.419 |
| Renderimi ANSI për një qelizë të vetme                   |     0.427 |
| Kodimi i diferencave gjatë rrotullimit                   |     1.383 |
| Renderimi ANSI gjatë rrotullimit                         |     1.202 |

### Parashikimi dhe sinkronizimi i gjendjes

Në tabelë njësia për parashikimin është `ns`, ndërsa për pjesën tjetër është `µs`.

| Testi                                                  | Mesatarja |
| ---------------------- | ----: |
| Parashikimi i shtypjes së tastit                       |      44.2 |
| Kodimi i diferencave të fjalorit SSP                   |     47.91 |
| Rikomponimi i fragmenteve SSP 280 B në rend të kundërt |     88.01 |

### Metodologjia e vlerësimit

Analizës VT i jepen në mënyrë të përsëritur kuadro 200×60 të gjeneruara paraprakisht, duke mbuluar ASCII të pastër, CJK, SGR dhe rrotullimin e ekranit; diferencat dhe renderimi maten veçmas për ekranin e plotë dhe për rishkrimin e një qelize të vetme; parashikimi mat radhitjen e një shtypjeje tasti dhe jehonën lokale; për fragmentet SSP maten kompresimi i 40 kuadrove dhe rikomponimi në rend të kundërt i 280 bajteve.

### Riproduktimi

```sh
cargo bench -p bbb-term --bench term_hotpath
```
