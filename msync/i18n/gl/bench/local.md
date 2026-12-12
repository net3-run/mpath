### Bucle local

O enlace de bucle non presenta latencia de rede nin perda de paquetes; úsase para observar o protocolo, o hash e a carga sobre o disco. A máquina de probas é un Apple M2 Max (12 núcleos, 64 GiB), macOS 27.0.1; `msync` execútase en bucle UDP de catro portas con `serve` e `sync`, mentres que `rsync 3.5.2` realiza a copia dun directorio local. Cada grupo execútase alternativamente 5 veces e tómase a mediana; antes e despois da transferencia calcúlase unha verificación completa de SHA-256, e desactívanse os rexistros de depuración.

En modo incremental, `rsync` usa `--no-whole-file --modify-window=-1` para evitar que a comprobación por defecto do tempo de modificación a nivel de segundo ignore reescrituras de fracción de segundo; `rsync` usa `--delete` e `msync` usa `--no-gitignore` para alinear o directorio completo con `rsync`.

Sincronización completa:

| Escenario           | Nº de ficheiros |   Volume de datos |   msync | rsync -a | Ratio de tempo |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Carga mixta nun só ficheiro |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Ficheiros pequenos         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Repositorio de código fonte       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Orixe de crate       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Memoria máxima:

| Escenario           |   msync |   rsync |
| :------------- | ------: | ------: |
| Carga mixta nun só ficheiro | 568 MiB | 9.2 MiB |
| Ficheiros pequenos         |  26 MiB | 9.3 MiB |
| Repositorio de código fonte       |  74 MiB |  10 MiB |
| Orixe de crate       |  85 MiB |  23 MiB |

Sincronización incremental: reescribíronse 4 KiB no ficheiro máis grande; no escenario dun só ficheiro reescribíronse ademais 1 MiB:

| Escenario           |        Volume de cambios |   msync | rsync -a | Ratio de tempo |
| :------------- | ------------: | ------: | -------: | -----: |
| Carga mixta nun só ficheiro | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Repositorio de código fonte       |         4 KiB |   78 ms |   129 ms |  1.65x |
| fonte do crate |         4 KiB |   72 ms |   199 ms |  2.76x |

En escenarios de copia completa dun único ficheiro, `msync` mantén un volume de transferencia estable duns 539 MiB, mentres que `rsync` transfire 1153 MiB orixinais; o texto comprimible redúcese considerablemente tras aplicar zstd, mentres que os fragmentos aleatorios non comprimibles conservan practicamente o seu tamaño orixinal. Nos escenarios incrementais, `msync` só transfire resumos de bloques e bloques modificados, cun tamaño comprendido entre 24 e 62 KiB; os demais bloques reutilízanse directamente dos ficheiros locais anteriores.

Cando o ancho de banda do bucle é suficiente e a latencia se aproxima a cero, a reconstrución incremental local de `rsync` xa é suficientemente rápida, polo que `msync` resulta máis lento ca `rsync` nas copias incrementais dun único ficheiro. Nas ligazóns de Internet pública, o factor limitante das copias incrementais é a latencia de ida e volta, non o disco local; nese caso, a transferencia por bloques e a reutilización local de `msync` ofrecen máis vantaxes, como se mostra nos datos reais de Internet pública da sección anterior.

A memoria máxima de `msync` é superior á de `rsync`, debido principalmente ao conxunto de páxinas de recepción de `hio` e á xanela de datos en tránsito de `mpath`. Polo momento mantense en función do pico; posteriormente poderá reducirse segundo a MTU do camiño e os bytes en tránsito.

Reprodución:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
