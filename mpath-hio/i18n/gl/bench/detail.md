### Comparación local de extremo a extremo

Entorno de avaliación: Apple M2 Max (12 núcleos, 64 GiB), macOS aarch64; paridade `0x325c8c49406cb3d4`.

#### Rendemento do fluxo

Unidade da táboa: `MiB/s`; canto maior sexa o valor, mellor. O factor relativo é a implementación actual dividida pola implementación de referencia correspondente:

| Implementación  | stream | Relativo a mpath | Relativo a tcp | Relativo a quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latencia de ida e volta

Unidade da táboa: `µs`; canto menor sexa o valor, mellor:

| Implementación  | P50 | P95 | Relativo a mpath P50 | Relativo a mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Comando para reproducir:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Datos orixinais: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Camiño quente interno

Data da avaliación: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Cero copia e conxunto de páxinas

Unidade de latencia da táboa: `ns`; unidade de rendemento: `GiB/s`.

| Camiño                    |   Latencia |  Rendemento |
| ----------------------- | -----: | ----: |
| GRO compartida con cero copia, 44 segmentos    |  187.2 | 302.0 |
| GRO con copia, 44 segmentos          | 1590.4 |  35.6 |
| Conxunto de páxinas seal/open 1380 B   |  183.6 |   7.0 |
| Copia en heap seal/open 1380 B |  179.3 |   7.2 |

O rendemento de GRO calcúlase segundo os bytes fragmentados ou copiados, sen incluír o procesamento posterior do protocolo; tanto o camiño do conxunto de páxinas como o de heap inclúen unha operación completa seal/open.

#### Rolda temporizada

Unidade do tempo total da táboa: `ns`; o tempo por sesión calcúlase repartindo o total entre o número de sesións.

| Número de sesións |    Tempo total | Por sesión |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP e TCP

Unidade de latencia da táboa: `µs`; unidade de rendemento: `MiB/s`.

| Referencia                 |  Latencia |  Rendemento |
| -------------------- | ----: | ----: |
| UDP: envío e recepción por lotes, 64×1380 | 352.0 | 239.3 |
| TCP: ida e volta en bucle, 1380 B  |  37.2 |  70.8 |

#### Método de avaliación

O camiño compartido de GRO só fragmenta paquetes de máis de 44 segmentos; o camiño de copia replica a mesma cantidade de bytes. Tanto o camiño do conxunto de páxinas como o de heap realizan unha operación completa seal/open de 1380 bytes. Na referencia UDP, cada rolda envía 64 datagramas de 1380 bytes e recíbense todos; na referencia TCP, realízase unha ida e volta na conexión de bucle; na rolda temporizada, execútase unha vez un upsert e un escaneo de expiración con 1, 64, 1024 e 10000 sesións.

#### Reprodución

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
