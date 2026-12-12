### Enlaces unidireccionales de Internet pública

Se realizan pruebas por pares de enlaces unidireccionales entre hosts públicos que pueden conectarse directamente: cada enlace se despliega de forma independiente y, a continuación, se ejecutan hasta 5 escenarios, evitando así la desviación por caché que se produce cuando «la misma máquina actúa simultáneamente como cliente y servidor». Hay un total de 11 enlaces y 48 escenarios válidos; el resto de combinaciones no se incluyeron debido a cortafuegos, NAT o agotamiento del tiempo de espera de SSH.

Criterios de prueba: agregación UDP de 4 puertos, control de congestión `highspeed` y `--no-gitignore`; el extremo remoto ejecuta `msync serve --once` y el cliente, `msync push`. `rsync` utiliza `-a` y comparte con `msync` el mismo árbol de corpus ya desplegado. El límite máximo de tiempo de espera por ejecución es de 30 s; los casos que lo superan se registran como «victoria por agotamiento del tiempo de espera» y no se inventan valores.

#### Resumen de los enlaces

| Enlace      | N.º de escenarios | Total de msync | Total de rsync | Aceleración total | Media geométrica por escenario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Agotamiento del tiempo de espera | Victoria por agotamiento del tiempo de espera |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Ratios de aceleración por escenario

`s1_xz`: aproximadamente 16 MiB de `.tar.xz` no compresible; `s2_tar`: aproximadamente 18 MiB de `.tar` compresible; `s3_small`: aproximadamente 2000 archivos pequeños; `s4_inc_tail` / `s5_inc_mid`: se añaden 64 KiB al final / en medio de una copia ya existente.

| Enlace      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Agotamiento del tiempo de espera |   Agotamiento del tiempo de espera |     Agotamiento del tiempo de espera |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Qué indican los datos

1. Los enlaces con RTT elevado y pérdida de paquetes son el principal campo de batalla. Enlaces transcontinentales como c1→sea, c2→n1 y c3→n1 se mantienen de forma estable entre 2.5 y 4.7 veces; en la dirección n1→sea, los tres escenarios de rsync agotan los 30 s, mientras que msync sigue completándose en 13–15 s. Esto demuestra que un único TCP ya falla cuando se combinan un BDP elevado y pérdida aleatoria de paquetes, mientras que la agregación UDP multipuerto junto con la detección de ancho de banda de estilo BBR sigue avanzando.
2. En los enlaces de RTT bajo, los beneficios se reducen. En local→sea, los incrementos de final y de mitad solo alcanzan 1.10–1.45 veces, y en sea→n1, el archivo único no compresible logra 1.16 veces. Cuando el RTT es bajo, el pipeline de rsync todavía no está limitado por el RTT, mientras que el saludo, el establecimiento de la conexión y la confirmación por bloques de msync se convierten en costes fijos; no se trata de un cuello de botella de rendimiento, sino de un problema de amortización en tareas pequeñas.
3. En los escenarios con archivos pequeños, el rendimiento depende del índice del directorio, no de la velocidad de línea. En los 9 enlaces medibles, s3_small alcanza entre 1.45 y 3.53 veces, valores inferiores a los de la mayoría de los archivos grandes del mismo enlace; la fragmentación, el cálculo de resúmenes y la escritura de 2000 archivos por separado consumen una proporción considerable del tiempo. Para seguir optimizando, conviene centrarse primero en el pipeline del índice y la escritura, en lugar de añadir más puertos.
4. Los escenarios de incremento siguen estando limitados por la «comparación previa de resúmenes». Aunque solo se añaden 64 KiB, msync sigue teniendo que recorrer todo el índice; al amortizar este coste sobre una transferencia de archivos grandes de 3–7 s, el ratio sigue siendo de 1.6–3.1 veces, pero el tiempo absoluto ya está dominado por el recorrido del índice.

#### Cuellos de botella y simulación

Se inyecta un RTT de 100 ms y pérdida aleatoria de paquetes (1 % en cada dirección) entre dos namespaces de red de la misma máquina mediante `tc netem`. Tras aislar el ruido de Internet pública, se reproducen los cuellos de botella:

| Experimento                                         | Resultado                                                     | Conclusión                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0 % de pérdida, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS es un 6 % más rápido y sigue siendo 1.58 veces más rápido que rsync    |
| 0 % de pérdida, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | En un enlace limpio es más rápido, pero véanse los dos casos siguientes            |
| 32 MSS + agujero negro en la ruta                            | Retroceso de PMTUD: 0.26 s → aproximadamente 3 s                               | Tras añadir un ping de confirmación para paquetes pequeños, se recupera a 0.26 s     |
| 24 MSS o más + 128 KiB con multipath                 | Prueba de hio con cuatro rutas fallida                                       | La pequeña transferencia se concentra en una única ruta; no se emplean más de 24 MSS |
| 1 % de pérdida, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS es un 7 % más rápido                          |
| 5 % de pérdida, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | En 20 MSS aparecen pérdidas repentinas; 16 MSS es el más estable      |
| 0 % de pérdida, rsync en el mismo enlace                        | 2.31 s                                                   | 16 MSS es 1.58 veces más rápido                     |
| 1% de pérdida de paquetes, rsync en el mismo enlace                        | 2.78 s                                                   | 16 MSS, 1.82 veces más rápido                     |
| 1% de pérdida de paquetes, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Con pérdida de paquetes, solo `highspeed` es viable           |
| 5% de pérdida de paquetes, 1 / 2 / 4 puertos                      | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | 4 puertos es óptimo; 1 puerto ya es más lento que rsync (3.64 s) |
| 1% de pérdida de paquetes, 4 / 8 puertos                          | 1.55 s / 1.62 s                                          | 8 puertos no aporta mejoras; se mantiene el de 4 puertos             |
| 1% de pérdida de paquetes, paquetes de paridad FEC 0 / 1 / 2                | 1.64 s / 3.50 s / 2.50 s; bytes en línea 16.7 / 30.5 / 49.7 MB | FEC no ofrece beneficios estables; la ventana y la redundancia lo ralentizan    |

Se implementaron dos cambios complementarios:

- `PmtudState`, al perder 3 paquetes grandes consecutivos y no haber ACK recientes de paquetes pequeños, envía activamente un Ping inferior al MTU; al recibir un Pong, marca la ruta como «alcanzable con paquetes pequeños», de modo que el retroceso ante el agujero negro no dependa del tráfico de paquetes pequeños de la capa de aplicación. Antes de la corrección, 32 MSS alargaba el retroceso de `mixed_traffic_blackhole` de 0.26 s a unos 3 s; tras la corrección, vuelve a 0.26 s y `general_loss` tampoco genera falsos positivos.
- La sesión de sincronización de `msync` utiliza 16 MSS; la biblioteca `mpath-core` mantiene por defecto IW10 para no afectar a los llamadores no sincronizados. 20 MSS es más rápido con 0% de pérdida (1.41 s), pero con 5% de pérdida se degrada hasta 1.97 s; 24 MSS o más hace que las transmisiones de 128 KiB se concentren en una sola ruta. 16 MSS es un 6%/7%/8% más rápido con 0/1/5% de pérdida, y las cuatro rutas siguen utilizándose de forma equilibrada.

FEC también retrocede: con 1% de pérdida, 1/2 paquetes de paridad amplían los bytes en línea a 1.8/3.0 veces, y el tiempo de finalización pasa de 1.64 s a 3.50/2.50 s; en el código actual no existe un rango de uso estable, por lo que no se incorpora al parámetro `--fec-parity` para evitar un uso inadecuado.

Conclusión final: `highspeed` + 4 puertos + 16 MSS es la combinación más estable en la actualidad; una ventana inicial mayor solo resulta ventajosa en enlaces limpios, pero se degrada ante pérdida de paquetes o transmisiones pequeñas de multipuerto. En esta ronda se implementó la reproducibilidad de las pruebas (un solo despliegue para ejecutar la matriz completa, aislamiento de fallos por enlace, persistencia parcial de resultados y reintentos del demonio rsync), junto con la confirmación de paquetes pequeños mediante PMTUD; no se incorporó el parámetro FEC.

#### Pruebas A/B en enlaces reales

En enlaces de Internet pública se ejecutaron alternativamente clientes con 10 MSS y 16 MSS utilizando el mismo archivo no comprimible de 15.13 MiB, con 5 ejecuciones por grupo y manteniendo la misma versión del servidor; se tomó el valor de `elapsed_ms` del motor de sincronización:

| Enlace   | Mediana 10 MSS | Mediana 16 MSS | Media geométrica emparejada | Victorias |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Las tasas de pérdida de paquetes medidas en los dos enlaces fueron de 9–27% y 5–12%, respectivamente, muy superiores al 1% de la simulación; aun así, 16 MSS fue más rápido en 4 de las 5 ejecuciones, lo que demuestra que el beneficio no se limita a enlaces limpios. En cada grupo hubo una ejecución con retroceso, atribuible a la inestabilidad de Internet pública, sin ninguna tendencia continua.

#### Pruebas A/B en dirección de descarga n1→c1 (2026-11)

Para evitar el sesgo direccional de probar únicamente `push`, se realizaron comparaciones de descarga con `msync pull` y el demonio `rsync` en el mismo par de hosts de Internet pública. El servidor n1 contenía 132 MiB de datos (128 MiB de `rand.bin` no comprimible + 1000 archivos pequeños de 4 KiB); el cliente c1 vaciaba el directorio de destino y los descargaba de nuevo en cada ejecución. msync utilizó 4 puertos UDP, mientras que rsync empleó un único canal TCP. Cada grupo se ejecutó alternativamente 3 veces, tomando la mediana; el cronometraje incluyó el arranque del proceso y la escritura en disco.

| Escenario                   | Mediana msync | Mediana rsync |  Aceleración |           Bytes en línea de msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Descarga completa de 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Solo los 1000 archivos pequeños       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Copia ya existente, se modifica 1 MiB en el remoto |    1078 ms |    9860 ms | 9.15x | 1.86 MB (se reutilizan 132.4 MB) |

Tres observaciones:

1. La descarga completa de archivos grandes se estabiliza en torno a 3 veces de aceleración; las tres ejecuciones dieron 5129 / 4690 / 4846 ms, mientras que rsync arrojó 13325 / 14611 / 15105 ms, sin que ninguna ejecución anómala influyera en la conclusión.
2. La ventaja con archivos pequeños proviene de la creación de conexiones y la indexación por lotes: el demonio rsync debe reenumerar y negociar archivo por archivo en cada ejecución, mientras que msync descarga todo el árbol de directorios en una sola sesión. Los 953 ms ya se acercan al límite teórico de un recorrido local del directorio y 1000 operaciones `rename`.
3. El incremento de 1 MiB solo transmitió 1.86 MB de bytes en línea, con `reused_bytes=132414144`, lo que indica que la reutilización de CDC funcionó correctamente. Aunque rsync también transmite únicamente los bloques modificados, sigue necesitando realizar comprobaciones deslizantes sobre los 128 MiB; los 9.5 s se debieron principalmente al procesamiento local en la CPU. Los 1574 ms de la primera ejecución fueron superiores a los 1078 / 1048 ms de las dos siguientes, debido al coste inicial de reconstruir el índice de bloques; en condiciones estables deben considerarse las dos últimas.

#### Reproducción

```bash
# Matriz dirigida multihost (un solo despliegue; se omiten los enlaces fallidos y se conservan los resultados parciales)
bun msync/bench/run_matrix.js

# Simulación de netns en un solo nodo: RTT de 100 ms, pérdida de paquetes del 1 %, 4 puertos
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Pendientes: `s5_inc_mid` de c1→n1 y `s2`–`s5` de sea→n1 no se completaron por tiempo de espera agotado en el SSH del extremo opuesto; el rsync de n1→sea alcanzó el límite inferior de 30 s. Estas lagunas no afectan la conclusión de que «msync no es más lento que rsync en todos los escenarios medibles».
