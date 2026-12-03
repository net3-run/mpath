Dema nirxandinê: 2026-12-01; Apple M2 Max (12-core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Parsekirina VT

Yekeya di tabloyê de `MiB/s` e, her ku mezin be çêtir e; têketin hemî yek çarçove ji ekraneke 200×60 in.

| Barkirin                                | Berhemdan |
| --------------------------- | -----: |
| SGR dubare                              |    1039.1 |
| ASCII saf                               |     700.3 |
| ANSI/UTF-8 têkel                        |     673.0 |
| Lehiya şihitandinê                      |     507.5 |
| CJK saf                                 |     315.8 |
| CJK têkel                               |     206.3 |
| ANSI/UTF-8 têkel (bi girtina snapshotê) |     662.9 |

### Cudahî û Renderkirin

Yekeya di tabloyê de `µs` e, her ku piçûk be, çêtir e.

| Operasyon                                         | Navîn |
| ------------------------ | ----: |
| Kodkirina cudahiyê                                | 19.67 |
| Kodkirina cudahiyê (nivîsîn di tampona dubare de) | 19.90 |
| Çûnûhatina cudahiyê                               | 51.40 |
| Dekodkirina cudahiyê                              | 30.39 |
| Renderkirina ANSI                                 | 27.46 |
| Kodkirina cudahiyê ya yek xaneyê                  | 0.419 |
| Renderkirina ANSI ya yek xaneyê                   | 0.427 |
| Kodkirina cudahiyê ya şihitandinê                 | 1.383 |
| Renderkirina ANSI ya şihitandinê                  | 1.202 |

### Pêşbînî û Senkronîzasyona Rewşê

Di tabloyê de yekeya pêşbînîyê `ns` e, yekeyên din `µs` in.

| Pîvan                                       | Navîn |
| ---------------------- | ----: |
| Pêşbîniya bişkojê                           |  44.2 |
| Kodkirina cudahiyê ya ferhenga SSP          | 47.91 |
| Berhevkirina berevajî ya perçeyên SSP 280 B | 88.01 |

### Rêbaza Nirxandinê

Parsekirina VT çarçoveyên 200×60 ên berê çêkirî bi dubareyî wek têketinê dide, û ASCII saf, CJK, SGR û lehiya şihitandinê vedihewîne; Cudahî û renderkirin bi cuda li ser ekrana tevahî û guherandina yek xaneyê têne pîvan; Pêşbînî carekê têxistina bişkokê di dorê de û dengvedana herêmî dipîve; Perçekirina SSP pêçana 40 çarçoveyan û berhevkirina berevajî ya 280 baytan dipîve.

### Dubarekirin

```sh
cargo bench -p bbb-term --bench term_hotpath
```
