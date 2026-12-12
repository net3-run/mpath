### Enlace unidireccional de Internet pública

Realizar probas parellas e unidireccionais entre hosts públicos que poidan conectarse directamente: implantar cada enlace por separado e executar despois, por orde, ata 5 escenarios para evitar a desviación por caché que se produce cando «a mesma máquina actúa simultaneamente como cliente e servidor». Hai 11 enlaces e 48 escenarios válidos; as demais combinacións non se incluíron por mor de firewalls, NAT ou tempos de espera esgotados en SSH.

Criterios de proba: agregación UDP de 4 portos, control de congestión `highspeed` e `--no-gitignore`; o extremo oposto executa `msync serve --once` e o cliente `msync push`. `rsync` usa `-a` e comparte co `msync` o mesmo árbol de corpus xa implantado. O límite máximo de tempo por execución é de 30 s; os casos que o superan rexístranse como «vitoria por tempo esgotado», sen fabricar valores.

#### Resumo dos enlaces

| Enlace      | Nº de escenarios | Total de msync | Total de rsync | Aceleración total | Media xeométrica por escenario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Tempo esgotado | Vitoria por tempo esgotado |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Razóns de aceleración por escenario

`s1_xz`: aproximadamente 16 MiB de `.tar.xz` non comprimible; `s2_tar`: aproximadamente 18 MiB de `.tar` comprimible; `s3_small`: aproximadamente 2000 ficheiros pequenos; `s4_inc_tail` / `s5_inc_mid`: engadido incremental de 64 KiB ao final / ao medio dunha copia xa existente.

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
| n1→sea    |  Tempo esgotado |   Tempo esgotado |     Tempo esgotado |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Que indican os datos

1. Os enlaces con RTT elevado e perda de paquetes son o principal campo de batalla. Enlaces transcontinentais como c1→sea, c2→n1 e c3→n1 manteñen de maneira estable aceleracións de 2.5–4.7 veces; na dirección n1→sea, os tres escenarios de rsync esgotaron os 30 s, mentres que msync completou as execucións en 13–15 s. Isto demostra que unha única conexión TCP xa deixa de funcionar cando se combinan un BDP elevado e perdas aleatorias de paquetes, mentres que a agregación UDP multipoorto xunto coa estimación de ancho de banda ao estilo BBR segue avanzando.
2. Nos enlaces de RTT baixo, as vantaxes redúcense. Nos incrementos de final / medio de local→sea a aceleración é de só 1.10–1.45 veces, e no ficheiro único non comprimible de sea→n1 é de 1.16 veces. Cando o RTT é baixo, o encadeamento de rsync aínda non está limitado polo RTT, polo que o manexo de conexión, o establecemento da ligazón e a confirmación por bloques de msync pasan a ser custos fixos; non se trata dun limiar de rendemento, senón dun problema de amortización en tarefas pequenas.
3. Nos escenarios con ficheiros pequenos, o rendemento depende do índice do directorio, non da velocidade da liña. En 9 enlaces medibles, s3_small ofrece aceleracións de 1.45–3.53 veces, inferiores ás da maioría dos ficheiros grandes do mesmo enlace; a fragmentación de 2000 ficheiros, a xeración dos resumos e a gravación individual ocupan unha parte considerable do tempo. Para seguir optimizando, cómpre priorizar o encadeamento do índice e da gravación en lugar de engadir máis portos.
4. Os escenarios incrementais seguen limitados pola «comparación previa de resumos». Aínda que só se engaden 64 KiB, msync debe escanear o índice completo; tras amortizar este custo nunha transferencia de ficheiros grandes de 3–7 segundos, aínda se obtén unha aceleración de 1.6–3.1 veces, pero o tempo absoluto queda dominado polo percorrido do índice.

#### Limiares e simulación

Inxectar 100 ms de RTT e perdas aleatorias de paquetes (1% en cada dirección) mediante `tc netem` entre dous espazos de nomes de rede da mesma máquina, illando o ruído da Internet pública, para reproducir os limiares:

| Experimento                                         | Resultado                                                     | Conclusión                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% de perda, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS é un 6% máis rápido e aínda supera rsync por 1.58 veces    |
| 0% de perda, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Nunha liña limpa é máis rápido, pero véxanse os dous casos seguintes            |
| 32 MSS + burato negro na ruta                            | Retroceso de PMTUD: 0.26 s → aproximadamente 3 s                               | Tras engadir ping de confirmación para paquetes pequenos, recupera os 0.26 s     |
| 24 MSS ou máis + 128 KiB en múltiples rutas                 | A proba de catro rutas de hio falla                                       | As pequenas transferencias concéntranse nunha única ruta; non se usan 24 MSS nin máis |
| 1% de perda, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS é un 7% máis rápido                          |
| 5% de perda, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | En 20 MSS aparecen perdas repentinas; 16 MSS é o máis estable      |
| 0% de perda, rsync no mesmo enlace                        | 2.31 s                                                   | 16 MSS é 1.58 veces máis rápido                     |
| 1% de perda de paquetes, rsync na mesma ligazón                        | 2.78 s                                                   | 16 MSS, 1.82 veces máis rápido                     |
| 1% de perda de paquetes, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Con perda de paquetes, só `highspeed` é viable           |
| 5% de perda de paquetes, 1 / 2 / 4 portos                      | 30 / 59 / 70 Mbps（4.26 / 2.14 / 1.82 s）                | 4 portos é o mellor; 1 porto xa é máis lento ca rsync 3.64 s |
| 1% de perda de paquetes, 4 / 8 portos                          | 1.55 s / 1.62 s                                          | 8 portos non ofrecen mellora; mantense os 4 portos             |
| 1% de perda de paquetes, FEC 0 / 1 / 2 paquetes de paridade                | 1.64 s / 3.50 s / 2.50 s；bytes en liña 16.7 / 30.5 / 49.7 MB | FEC non ofrece beneficios estables; pola contra, a xanela e a redundancia ralentízan a transmisión    |

Con base nisto, implementáronse dúas modificacións complementarias:

- `PmtudState`, cando se perden 3 paquetes grandes consecutivos e non hai ACKs recentes de paquetes pequenos, envía activamente un Ping inferior ao MTU; ao recibir un Pong, marca esa ruta como «accesible para paquetes pequenos», permitindo que o retroceso do burato negro sexa rápido e deixe de depender do tráfico de paquetes pequenos da capa de aplicación. Antes da corrección, 32 MSS prolongaba o retroceso de `mixed_traffic_blackhole` de 0.26 s a uns 3 s; despois da corrección volve a 0.26 s, e `general_loss` tampouco emite falsos positivos.
- A sesión de sincronización de `msync` usa 16 MSS, mentres que a biblioteca `mpath-core` mantén por defecto IW10 para non afectar as chamadas non sincronizadas. 20 MSS é máis rápido con 0% de perda de paquetes（1.41 s）, pero con 5% degrádase a 1.97 s; 24 MSS ou máis fai que as transmisións de 128 KiB se concentren nunha única ruta. 16 MSS é un 6%/7%/8% máis rápido con 0/1/5% de perda de paquetes, e as catro rutas continúan utilizándose de forma equilibrada.

O FEC tamén retrocede: cun 1 % de perda de paquetes, 1/2 paquetes de paridade amplían os bytes en liña a 1,8/3,0 veces, pero o tempo de finalización pasa de 1,64 s a 3,50/2,50 s; no código actual non hai ningunha zona de aplicación estable, polo que non se inclúe o parámetro `--fec-parity` para evitar un mal uso.

Conclusión final: `highspeed` + 4 portas + 16 MSS é a combinación máis estable no momento; unha fiestra inicial máis grande só é vantaxosa en enlaces limpos, e fronte a perda de paquetes ou transmisións pequenas de múltiplas rutas degrada. Nesta rolda implementouse a reproducibilidade da referencia (unha única implantación para executar toda a matriz, illamento de fallidos por enlace, persistencia de resultados parciais e reintento do demonio de rsync) e a confirmación de paquetes pequenos de PMTUD; o parámetro FEC non se inclúe.

#### Enlaces reais A/B

En enlaces de rede pública, executouse alternativamente o mesmo ficheiro incompresible de 15,13 MiB co cliente de 10 MSS e co de 16 MSS, 5 roldas por grupo, co servidor a manter a mesma versión; tívose en conta o `elapsed_ms` do motor de sincronización:

| Enlace | Mediana 10 MSS | Mediana 16 MSS | Media xeométrica emparellada | Vitorias |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

As taxas de perda de paquetes medidas nos dous enlaces foron de 9–27 % e 5–12 % respectivamente, moito máis altas que o 1 % da simulación, pero 16 MSS seguiu sendo máis rápido en 4/5 roldas, o que indica que o beneficio non é exclusivo dos enlaces limpos. Cada grupo tivo unha rolda de retroceso, atribuíbel á inestabilidade da rede pública, sen ningunha tendencia continua.

#### Dirección A/B de descarga n1→c1 (2026-11)

Para evitar un sesgo direccional ao medir só `push`, realizouse tamén unha comparación de descarga con `msync pull` e o demonio de `rsync` no mesmo par de anfitrións de rede pública. O servidor n1 garda 132 MiB de corpus (128 MiB de `rand.bin` incompresible + 1000 ficheiros pequenos de 4 KiB), e o cliente c1 baleira o directorio de destino en cada rolda e volve descargar; msync usa 4 portas UDP e rsync unha única conexión TCP. Cada grupo executouse alternativamente en 3 roldas, tomando a mediana; o cronometrixo inclúe o inicio do proceso e a gravación en disco.

| Escenario | Mediana msync | Mediana rsync | Aceleración | Bytes en liña de msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Descarga completa de 132 MiB |    4846 ms |   14611 ms | 3,02x |                 138,5 MB |
| Só 1000 ficheiros pequenos       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Xa había unha copia; modificación remota de 1 MiB |    1078 ms |    9860 ms | 9.15x | 1.86 MB (reutilización de 132.4 MB) |

Tres observacións:

1. A descarga completa de ficheiros grandes mantense estable arredor de 3 veces; as tres roldas foron de 5129 / 4690 / 4846 ms, mentres que rsync foi de 13325 / 14611 / 15105 ms, sen que ningún valor atípico dunha soa rolda condicionase a conclusión.
2. A vantaxe dos ficheiros pequenos vén da creación de conexions e da indexación por lotes: o daemon de rsync debe volver enumerar e negociar ficheiro a ficheiro en cada rolda, mentres que msync baixa o directorio completo nunha única sesión; 953 ms xa está preto do límite inferior de percorrer o directorio local e executar 1000 chamadas a `rename`.
3. O incremento de 1 MiB só transmitiu 1.86 MB de bytes en liña, con `reused_bytes=132414144`, o que indica que a reutilización de CDC funcionou; rsync, aínda que tamén só transmite os bloques modificados, debe realizar unha comprobación deslizante sobre 128 MiB, e os 9.5 s gastáronse principalmente na CPU local. Os 1574 ms da primeira rolda son superiores aos 1078 / 1048 ms das dúas seguintes, polo custo de reconstruír o índice de bloques por primeira vez; para o estado estable, cómpre mirar as dúas últimas roldas.

#### Reprodución

```bash
# Matriz dirixida multihost (desenpregue unha soa vez; omítense as ligazóns fallidas e consérvanse os parciais)
bun msync/bench/run_matrix.js

# Simulación netns nun só nodo: 100 ms de RTT, 1 % de perda de paquetes, 4 portos
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Pendentes: o `s5_inc_mid` de c1→n1 e os `s2`–`s5` de sea→n1 non remataron porque o SSH do extremo oposto agotou o tempo; o rsync de n1→sea corresponde a un límite inferior de 30 s. Estas carencias non afectan á conclusión de que "msync non é nunca máis lento ca rsync en todos os escenarios medibles".
