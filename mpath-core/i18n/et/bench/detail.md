Hindamise aeg: 2026-12-01; Apple M2 Max (12 tuuma, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Andmetasandi latentsusaeg

Tabeli ühik on `ns`, mida väiksem, seda parem; 1k paketi silmuskatse tulemus on toodud paketi kohta.

| Jõudlustest                                                    |    Keskmine |
| ------------------------ | ----------: |
| Andmekaadri päise kodeerimine ja dekodeerimine                 |        60.8 |
| ACK-kaadri kodeerimine ja dekodeerimine                        |       104.0 |
| 1k paketi saatmine ja vastuvõtmine silmuskatses (paketi kohta) |     1,067.6 |
| 1 MiB andmete järjestusest väljas kokkupanemine neljal teel    |   139,725.3 |
| SACK-i abil taastamine 4 tee ja 5% paketikao korral            | 1,610,945.6 |

### Andmetasandi läbilaskevõime

Tabeli ühik on `GiB/s`, mida suurem, seda parem.

| Jõudlustest                                                 | Läbilaskevõime |
| ------------------------ | ----: |
| Andmekaadri päise kodeerimine ja dekodeerimine              |          19.93 |
| 1 MiB andmete järjestusest väljas kokkupanemine neljal teel |           6.99 |
| SACK-i abil taastamine 4 tee ja 5% paketikao korral         |           0.75 |

1k paketi silmuskatse läbilaskevõime on 0.94 Mpps.

### Hindamismeetod

Iga jõudlustesti puhul tehti eraldi 3-sekundiline eelsoojendus, seejärel koguti 100 mõõtmistulemust ja arvutati keskmine. Päise ja ACK-i kodeerimisel ja dekodeerimisel kasutati 1300-baidist andmeosa; nelja tee taastamisel fikseeriti 5% paketikadu ja 1.3 MB kogumaht; järjestusest väljas kokkupanemisel kasutati 1 MiB sõnumit ning iga plokk saabus järjestusest väljas.

### Reprodutseerimine

```sh
cargo bench -p mpath-core --bench core_hotpath
```
