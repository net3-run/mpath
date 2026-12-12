Fecha de evaluación: 2026-11-27T04:28:40.131Z; en cada grupo de pruebas se verificó la consistencia del SHA256 completo antes y después de la transmisión.

### local->sea (canal rsync: ssh)

| Escenario | msync (s) |  Volumen transmitido | Velocidad (Mbps) | Reintentos | Tasa de pérdida de paquetes | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Archivo único incompresible `.tar.xz` |     3.454 | 16.63 MiB |       40.59 |   8796 | 28.15% |        3.254 |             - |
| Archivo único compresible `.tar`      |     1.001 |  4.54 MiB |       38.23 |   2299 | 52.13% |        4.521 |         0.838 |
| 2290 archivos pequeños descomprimidos |     1.012 |  3.88 MiB |       32.35 |    545 | 17.11% |        4.042 |         0.904 |
| Incremento al final +64 KiB         |     0.463 |  77.8 KiB |        1.39 |      0 |  0.00% |        0.851 |         0.553 |
| Incremento intermedio +64 KiB         |     0.352 |  37.1 KiB |        0.88 |      0 |  0.00% |        0.556 |         0.532 |

### c1->n1 (canal rsync: ssh)

| Escenario | msync (s) |  Volumen transmitido | Velocidad (Mbps) | Reintentos | Tasa de pérdida de paquetes | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Archivo único incompresible `.tar.xz` |     1.649 | 16.63 MiB |      119.71 |   1756 |  4.49% |        5.534 |             - |
| Archivo único compresible `.tar`      |     1.284 |  4.54 MiB |       47.24 |      0 |  0.00% |        2.911 |         2.271 |
| 2290 archivos pequeños descomprimidos |     1.462 |  3.93 MiB |       33.85 |      0 |  0.00% |        3.483 |         1.960 |
| Incremento al final +64 KiB         |     1.536 |  78.9 KiB |        1.32 |      0 |  0.00% |        1.769 |         1.763 |
| Incremento intermedio +64 KiB         |     1.008 |  37.5 KiB |        0.59 |      0 |  0.00% |        1.748 |         2.402 |

### c1->sea (canal rsync: daemon)

| Escenario | msync (s) |  Volumen transmitido | Velocidad (Mbps) | Reintentos | Tasa de pérdida de paquetes | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Archivo único incompresible `.tar.xz` |     3.926 | 16.63 MiB |       40.58 |    663 |  6.94% |       17.361 |             - |
| Archivo único compresible `.tar`      |     6.092 |  4.54 MiB |        6.79 |    322 | 11.55% |       17.550 |        11.437 |
| 2290 archivos pequeños descomprimidos |     3.393 |  3.95 MiB |       11.38 |    212 | 13.58% |       13.139 |        12.848 |
| Incremento al final +64 KiB         |     2.859 |  77.8 KiB |        0.27 |     11 | 12.78% |        7.732 |        10.951 |
| Incremento intermedio +64 KiB         |     1.777 |  37.5 KiB |

### c2->n1 (canal de rsync: demonio)

| Escenario                     | msync (s) |  Volumen en línea | Tasa (Mbps) | Reintentos | Tasa de pérdida de paquetes | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Archivo único no comprimible `.tar.xz` |     2.466 | 16.63 MiB |       85.72 |     60 |  0.00% |       13.237 |             - |
| Archivo único comprimible `.tar`      |     1.570 |  4.54 MiB |       39.06 |      0 |  0.00% |        8.224 |        10.285 |
| 2290 archivos pequeños descomprimidos        |     2.061 |  3.95 MiB |       23.35 |      0 |  0.00% |       11.963 |         9.271 |
| Incremento final +64 KiB         |     1.411 |  77.8 KiB |        0.91 |      0 |  0.00% |       12.039 |        11.979 |
| Incremento intermedio +64 KiB         |     1.325 |  37.5 KiB |        0.48 |      0 |  0.00% |        8.393 |         8.842 |

### c2->sea (canal rsync: daemon)

| Escenario                     | msync (s) |  Volumen transferido | Velocidad (Mbps) | Reintentos | Tasa de pérdida de paquetes | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Archivo único incompresible `.tar.xz` |     4.185 | 16.63 MiB |       39.09 |    877 |  7.38% |       22.430 |             - |
| Archivo único comprimible `.tar`      |     4.360 |  4.54 MiB |       12.31 |    324 | 16.72% |       10.131 |         7.993 |
| 2290 archivos pequeños descomprimidos        |     4.075 |  3.93 MiB |        9.52 |    196 |  3.08% |  >30s (tiempo agotado) |        11.439 |
| Incremento final +64 KiB         |     2.654 |  77.8 KiB |        0.40 |      7 |  4.24% |        7.727 |         8.533 |
| Incremento intermedio +64 KiB         |     4.153 |  37.5 KiB |        0.09 |      8 | 12.50% |        7.283 |         6.706 |

### n1->sea (canal rsync: daemon)

| Escenario                     | msync (s) |  Volumen transferido | Velocidad (Mbps) | Reintentos | Tasa de pérdida de paquetes | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Archivo único incompresible `.tar.xz` |     4.879 | 16.63 MiB |       33.60 |    752 |  5.68% |  >30s (tiempo agotado) |             - |
| Archivo único comprimible `.tar`      |     5.230 |  4.54 MiB |        9.48 |    308 |  5.04% |  >30s (tiempo agotado) |   >30s (tiempo agotado) |
| 2290 archivos pequeños descomprimidos        |     5.028 |  3.94 MiB |        7.64 |    363 | 18.64% |  >30s (tiempo agotado) |   >30s (tiempo agotado) |
| Incremento final +64 KiB         |     3.745 |  78.9 KiB |        0.36 |     10 |  2.56% |        6.884 |         5.211 |
| Incremento intermedio +64 KiB         |     2.250 |  37.5 KiB |        0.19 |      1 |  1.56% |        9.724 |         4.987 |

### sea->n1 (canal rsync: daemon)

| Escenario                     | msync (s) |  Volumen transferido | Velocidad (Mbps) | Reintentos | Tasa de pérdida de paquetes | rsync -a (s) | rsync -az (s) |
| :----------------------- | --------: | --------: | ----------: | -----: | -----: | -----------: | ------------: |
| Archivo único incompresible `.tar.xz` |     3.354 | 16.63 MiB |       43.27 |      0 |  0.00% |        6.266 |             - |
| Archivo único comprimible `.tar`      |     3.009 |  4.54 MiB |       13.79 |      0 |  0.00% |        6.375 |         5.793 |
| 2290 archivos pequeños descomprimidos        |     2.921 |  3.95 MiB |       11.87 |      0 |  0.00% |        7.944 |         6.678 |
| Incremento final +64 KiB         |     1.673 |  77.8 KiB |        0.41 |      0 |  0.00% |        5.175 |         3.767 |
| Incremento intermedio +64 KiB         |     1.476 |  37.5 KiB |        0.23 |      0 |  0.00% |        4.878 |         3.764 |

### Modo sin bloqueos y verificación de extracción

- `--cc smooth` `local->sea`: `s1_incomp.tar.xz` tardó `3.255s`, transferencia en red `16.63 MiB`, SHA256 coincide.
- `--cc smooth` `c1->n1`: `s1_incomp.tar.xz` tardó `1.642s`, transferencia por cable de `16.63 MiB`, SHA256 verificado.
- `pull` `local<-sea`: `s1_incomp.tar.xz` tardó `1.030s`, velocidad de `136.06 Mbps`, SHA256 verificado.

### Matriz de pruebas de 11 hosts heterogéneos (`rs.test`)

| Host    | Plataforma/Arquitectura | Nodo de compilación | hio_dns + hio_udp | 15 crates de mpath |
| :------ | :-------------------- | :------- | :---------------- | :-------------- |
| `local` | Arch Linux x86_64     | local    | PASS              | PASS            |
| `m2`    | macOS arm64           | m2       | PASS              | PASS            |
| `n1`    | Ubuntu arm64          | n1       | PASS              | PASS            |
| `c1`    | NixOS x86_64          | c1       | PASS              | PASS            |
| `c2`    | NixOS x86_64          | c2       | PASS              | PASS            |
| `c3`    | NixOS x86_64          | c3       | PASS              | PASS            |
| `sea`   | Ubuntu x86_64         | local    | PASS              | PASS            |
| `s1`    | NixOS x86_64          | local    | PASS              | PASS            |
| `winyx` | Windows x86_64        | winyx    | PASS              | PASS            |
| `warm`  | Windows arm64         | local    | PASS              | PASS            |
| `6t`    | NixOS arm64 (Android) | local    | PASS              | PASS            |

### Reproducción y datos originales

```sh
bun msync/bench/bench.js
```

Datos originales: [msync/bench/result.json](https://atomgit.com/net3/mpath/tree/main/msync/bench/result.json).
