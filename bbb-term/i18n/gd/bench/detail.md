Ùine measaidh: 2026-12-01; Apple M2 Max (12 croileagan, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Parsail VT

’S e `MiB/s` an t-aonad sa chlàr; is fheàrr na is àirde; ’s e aon fhrèam de sgrìn 200×60 a th’ ann an gach cuir-a-steach.

| Eallach                                                 | Truput |
| --------------------------- | -----: |
| SGR ath-aithriseach                                     | 1039.1 |
| ASCII glan                                              |  700.3 |
| ANSI/UTF-8 measgaichte                                  |  673.0 |
| Sgroladh sgrìn                                          |  507.5 |
| CJK glan                                                |  315.8 |
| CJK measgaichte                                         |  206.3 |
| ANSI/UTF-8 measgaichte (le glacadh-sgrìn air a chumail) |  662.9 |

### Eadar-dhealachaidhean is rèndaradh

’S e `µs` an t-aonad sa chlàr; is fheàrr na is lugha.

| Obrachadh                                                             | Cuibheas |
| ------------------------ | ----: |
| Còdachadh eadar-dhealachaidh                                          |    19.67 |
| Còdachadh eadar-dhealachaidh (a’ sgrìobhadh gu bufair ath-chleachdte) |    19.90 |
| Turas-mun-cuairt eadar-dhealachaidh                                   |    51.40 |
| Dì-chòdachadh eadar-dhealachaidh                                      |    30.39 |
| Rèndaradh ANSI                                                        |    27.46 |
| Còdachadh eadar-dhealachaidh aon cheill                               |    0.419 |
| Rèndaradh ANSI aon cheill                                             |    0.427 |
| Còdachadh eadar-dhealachaidh sgrolaidh                                |    1.383 |
| Rèndaradh ANSI sgrolaidh                                              |    1.202 |

### Ro-innse is sioncronachadh stàite

’S e `ns` aonad an ro-innse sa chlàr, agus `µs` aonad na còrr.

| Deuchainn                                                 | Cuibheas |
| ---------------------- | ----: |
| Ro-innse brùthaidh iuchrach                               |     44.2 |
| Còdachadh eadar-dhealachaidh faclair SSP                  |    47.91 |
| Ath-chruinneachadh bloighean SSP ann an òrdugh cùil 280 B |    88.01 |

### Modh measaidh

Thathar a’ biathadh frèamaichean 200×60 air an gineadh ro-làimh a-steach gu parsail VT a-rithist is a-rithist, a’ còmhdach ASCII glan, CJK, SGR agus sgroladh sgrìn; tha eadar-dhealachaidhean is rèndaradh air an tomhas fa leth air sgrìn iomlan agus air ath-sgrìobhadh aon cheill; tha ro-innse a’ tomhas aon bhrùthadh iuchrach ga chur air ciù agus mac-talla ionadail; tha bloighean SSP a’ tomhas teannachadh 40 frèam agus ath-chruinneachadh 280 bait ann an òrdugh cùil.

### Ath-riochdachadh

```sh
cargo bench -p bbb-term --bench term_hotpath
```
