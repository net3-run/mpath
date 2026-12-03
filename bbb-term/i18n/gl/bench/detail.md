Data de avaliación: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Análise de VT

Unidade na táboa `MiB/s`, canto maior mellor; as entradas son todas un fotograma dunha pantalla de 200×60.

| Carga                              | Rendemento |
| --------------------------- | -----: |
| SGR repetido                       |     1039.1 |
| ASCII puro                         |      700.3 |
| ANSI/UTF-8 mixto                   |      673.0 |
| Desprazamento de pantalla          |      507.5 |
| CJK puro                           |      315.8 |
| CJK mixto                          |      206.3 |
| ANSI/UTF-8 mixto (con instantánea) |      662.9 |

### Diferenzas e renderizado

Unidade na táboa `µs`, canto menor mellor.

| Operación                                                   | Media |
| ------------------------ | ----: |
| Codificación de diferenzas                                  | 19.67 |
| Codificación de diferenzas (escritura en búfer reutilizado) | 19.90 |
| Ida e volta de diferenzas                                   | 51.40 |
| Decodificación de diferenzas                                | 30.39 |
| Renderizado ANSI                                            | 27.46 |
| Codificación de diferenzas por cela                         | 0.419 |
| Renderizado ANSI por cela                                   | 0.427 |
| Codificación de diferenzas de desprazamento                 | 1.383 |
| Renderizado ANSI de desprazamento                           | 1.202 |

### Predición e sincronización de estado

Unidade de predición na táboa `ns`, as demais unidades `µs`.

| Referencia                                      | Media |
| ---------------------- | ----: |
| Predición de teclas                             |  44.2 |
| Codificación de diferenzas do dicionario SSP    | 47.91 |
| Reordenación inversa de fragmentos SSP de 280 B | 88.01 |

### Método de avaliación

A análise de VT aliméntase repetidamente con fotogramas prexerados de 200×60, cubrindo ASCII puro, CJK, SGR e desprazamento de pantalla; as diferenzas e o renderizado mídense por separado en pantalla completa e en modificación dunha soa cela; a predición mide a enquedaxe dunha tecla e o eco local; os fragmentos SSP miden a compresión de 40 fotogramas e a reordenación inversa de 280 bytes.

### Reprodución

```sh
cargo bench -p bbb-term --bench term_hotpath
```
