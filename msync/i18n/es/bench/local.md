### Bucle de retorno local

El enlace de bucle de retorno no tiene latencia de red ni pérdida de paquetes; se utiliza para observar el protocolo, el hash y la sobrecarga del disco. La máquina de pruebas es un Apple M2 Max (12 núcleos, 64 GiB) con macOS 27.0.1; `msync` se ejecuta en bucle de retorno UDP de cuatro puertos mediante `serve` y `sync`, mientras que `rsync 3.5.2` realiza la copia del directorio local. Cada grupo se ejecuta alternativamente 5 veces y se toma la mediana; antes y después de la transferencia se verifica el SHA-256 completo, y se desactivan los registros de depuración.

Para la sincronización incremental, `rsync` utiliza `--no-whole-file --modify-window=-1` para evitar que la detección de modificaciones a nivel de subsegundo se omita debido al tiempo de modificación predeterminado en segundos; `rsync` usa `--delete`, y `msync` utiliza `--no-gitignore` para alinearse con `rsync` en la totalidad del directorio.

Sincronización completa:

| Escenario | N.º de archivos | Tamaño de datos | msync | rsync -a | Relación de tiempo |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Carga mixta de un solo archivo | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Archivos pequeños | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Repositorio de código fuente | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| Origen de crate | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Memoria máxima:

| Escenario | msync | rsync |
| :------------- | ------: | ------: |
| Carga mixta de un solo archivo | 568 MiB | 9.2 MiB |
| Archivos pequeños | 26 MiB | 9.3 MiB |
| Repositorio de código fuente | 74 MiB | 10 MiB |
| Origen de crate | 85 MiB | 23 MiB |

Sincronización incremental: se modifican 4 KiB del archivo más grande; en el escenario de un solo archivo, además se modifica 1 MiB:

| Escenario | Cantidad de cambios | msync | rsync -a | Relación de tiempo |
| :------------- | ------------: | ------: | -------: | -----: |
| Carga mixta de un solo archivo | 1 MiB + 4 KiB | 1131 ms | 927 ms | 0.82x |
| Repositorio de código fuente | 4 KiB | 78 ms | 129 ms | 1.65x |
| Origen de crate | 4 KiB | 72 ms | 199 ms | 2.76x |

En el escenario de sincronización completa de un solo archivo, el volumen de transferencia estable de `msync` es de aproximadamente 539 MiB, mientras que `rsync` transfiere los 1153 MiB originales; el texto compresible se reduce considerablemente tras aplicarle zstd, mientras que los fragmentos aleatorios no compresibles mantienen prácticamente su tamaño original. En el escenario incremental, `msync` solo transfiere entre 24 y 62 KiB de resúmenes de bloques y bloques modificados; los demás bloques se reutilizan desde los archivos locales antiguos.

El ancho de banda del bucle de retorno es suficiente y la latencia es cercana a cero, por lo que la reconstrucción incremental local de `rsync` ya es suficientemente rápida; por ello, en la sincronización incremental de un solo archivo, `msync` es más lento que `rsync`. En una red pública, el cuello de botella de la sincronización incremental es la latencia de ida y vuelta, no el disco local; en ese caso, la transferencia por bloques y la reutilización local de `msync` resultan más ventajosas, como se muestra en los datos reales de red pública de la sección anterior.

La memoria máxima de `msync` es superior a la de `rsync`, principalmente debido al búfer de páginas de recepción de `hio` y a la ventana de datos en tránsito de `mpath`. Actualmente se reserva según el pico; posteriormente, se podrá ajustar según la MTU de la ruta y los bytes en tránsito.

Reproducción:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
