Ebaluazio-data: 2026-12-01; Apple M2 Max (12 nukleo, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT analisia

Taulako unitatea `MiB/s` da, handiagoa hobe; sarrerak 200×60 tamainako pantaila bateko fotograma bat dira guztiak.

| Karga                                    | Truputa |
| --------------------------- | -----: |
| SGR errepikatua                          |  1039.1 |
| ASCII hutsa                              |   700.3 |
| ANSI/UTF-8 nahasia                       |   673.0 |
| Korritze-isuria                          |   507.5 |
| CJK hutsa                                |   315.8 |
| CJK nahasia                              |   206.3 |
| ANSI/UTF-8 nahasia (argazkia mantenduta) |   662.9 |

### Diferentziak eta errendaketa

Taulako unitatea `µs` da, txikiagoa hobe.

| Eragiketa                                           | Batez bestekoa |
| ------------------------ | ----: |
| Diferentzia-kodetzea                                |          19.67 |
| Diferentzia-kodetzea (buffer berrerabilian idaztea) |          19.90 |
| Diferentzia-joanetorria                             |          51.40 |
| Diferentzia-deskodetzea                             |          30.39 |
| ANSI errendaketa                                    |          27.46 |
| Gelaxka bakarreko diferentzia-kodetzea              |          0.419 |
| Gelaxka bakarreko ANSI errendaketa                  |          0.427 |
| Korritzeko diferentzia-kodetzea                     |          1.383 |
| Korritzeako ANSI errendaketa                        |          1.202 |

### Aurreikuspena eta egoeraren sinkronizazioa

Taulan aurreikuspenen unitatea `ns` da; gainerakoena `µs`.

| Erreferentzia                                          | Batez bestekoa |
| ---------------------- | ----: |
| Tekla-aurreikuspena                                    |           44.2 |
| SSP hiztegiaren diferentzia-kodetzea                   |          47.91 |
| SSP zatien alderantzizko ordenako birkonposizioa 280 B |          88.01 |

### Ebaluazio-metodoa

VT analisiak aurrez sortutako 200×60 fotogramak behin eta berriz elikatzen ditu, ASCII hutsa, CJK, SGR eta korritze-isuria barne hartuta; diferentziak eta errendaketa pantaila osoan eta gelaxka bakarreko berridazketan neurtzen dira banaka; aurreikuspenak tekla bat ilaran jartzea eta tokiko oihartzuna neurtzen ditu; SSP zatien kasuan, 40 fotogramen konpresioa eta 280 byteko alderantzizko ordenako birkonposizioa neurtzen dira.

### Erreprodukzioa

```sh
cargo bench -p bbb-term --bench term_hotpath
```
