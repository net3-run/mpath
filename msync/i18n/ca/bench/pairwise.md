### Enllaç unidireccional de xarxa pública

Es fan proves parelles unidireccionals entre màquines públiques que es poden connectar directament: cada enllaç es desplega de manera independent i, tot seguit, s'executen fins a 5 escenaris, per evitar biaixos de memòria cau provocats pel fet que «la mateixa màquina faci alhora de client i de servidor». Hi ha 11 enllaços i 48 escenaris vàlids; les combinacions restants no s'han inclòs a causa de tallafoc, NAT o temps d'espera excedits a SSH.

Criteris de prova: agregació UDP de 4 ports, control de congestió `highspeed` i `--no-gitignore`; el costat remot executa `msync serve --once` i el client, `msync push`. `rsync` utilitza `-a` i comparteix amb `msync` el mateix arbre de corpus ja desplegat. El límit màxim de temps d'espera per prova és de 30 s; si s'excedeix, es registra com a «victòria per temps d'espera excedit» i no es fabriquen valors.

#### Resum dels enllaços

| Enllaç      | Nombre d'escenaris | Total de msync | Total de rsync | Acceleració total | Mitjana geomètrica per escenari |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Temps d'espera excedit | Victòria per temps d'espera excedit |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Relacions d'acceleració per escenari

`s1_xz`: aproximadament 16 MiB de `.tar.xz` incompressible; `s2_tar`: aproximadament 18 MiB de `.tar` compressible; `s3_small`: aproximadament 2000 fitxers petits; `s4_inc_tail` / `s5_inc_mid`: s'afegeixen 64 KiB d'un increment final / intermig a una còpia ja existent.

| Enllaç      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Temps d'espera excedit |   Temps d'espera excedit |     Temps d'espera excedit |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Què indiquen les dades

1. Els enllaços amb RTT elevat i pèrdua de paquets són el principal camp de batalla. Enllaços transcontinentals com c1→sea, c2→n1 i c3→n1 es mantenen estables entre 2.5 i 4.7 vegades; en la direcció n1→sea, els tres escenaris de rsync superen els 30 s, mentre que msync encara els completa en 13–15 s. Això demostra que un únic flux TCP ja falla quan es combinen un BDP elevat i pèrdues aleatòries de paquets, mentre que l'agregació UDP de múltiples ports juntament amb una detecció d'amplada de banda d'estil BBR continua avançant.
2. Els beneficis es redueixen en enllaços amb RTT baix. En local→sea, els increments finals i intermig només obtenen entre 1.10 i 1.45 vegades, i en sea→n1, el fitxer únic incompressible només arriba a 1.16 vegades. Quan l'RTT és baix, el pipeline de rsync encara no està limitat per l'RTT, de manera que l'intercanvi de saluts, la creació de l'enllaç i la confirmació de cada bloc de msync es converteixen en costos fixos; no es tracta d'un coll d'ampolla de rendiment, sinó d'un problema d'amortiment en tasques petites.
3. En l'escenari de fitxers petits, el rendiment depèn més de l'índex del directori que de la velocitat de línia. En els 9 enllaços mesurables, s3_small obté entre 1.45 i 3.53 vegades, valors inferiors als de la majoria de fitxers grans del mateix enllaç; la fragmentació, el càlcul dels sumaris i l'escriptura de 2000 fitxers un per un consumeixen una proporció considerable del temps. Per continuar millorant, cal prioritzar el pipeline d'indexació i escriptura en lloc d'afegir més ports.
4. Els escenaris d'increment encara estan condicionats per «comparar primer els sumaris». Tot i afegir-hi només 64 KiB, msync continua escanejant tot l'índex; després d'amortir aquest cost en transferències de fitxers grans de 3–7 s, encara s'obtenen entre 1.6 i 3.1 vegades, però el temps absolut ja està dominat pel recorregut de l'índex.

#### Colls d'ampolla i simulació

Entre dos espais de noms de xarxa de la mateixa màquina, s'injecta un RTT de 100 ms i pèrdues aleatòries de paquets (1% en cada direcció) mitjançant `tc netem`. Aïllant així el soroll de la xarxa pública, es reprodueixen els colls d'ampolla:

| Experiment                                         | Resultat                                                     | Conclusió                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% de pèrdues, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS és un 6% més ràpid i encara supera rsync per 1.58 vegades    |
| 0% de pèrdues, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | En un enllaç sense interferències és més ràpid, però vegeu els dos casos següents            |
| 32 MSS + forat negre a la ruta                            | Retrocés de PMTUD: 0.26 s → aproximadament 3 s                               | Després d'afegir pings de confirmació per paquets petits, es recupera fins a 0.26 s     |
| 24 MSS o més + múltiples camins de 128 KiB                 | La prova de quatre camins de hio falla                                       | Les transferències petites queden concentrades en un únic camí; per damunt de 24 MSS no s'utilitzen múltiples camins |
| 1% de pèrdues, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS és un 7% més ràpid                          |
| 5% de pèrdues, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | En 20 MSS es produeixen pèrdues esporàdiques; 16 MSS és el més estable      |
| 0% de pèrdues, rsync al mateix enllaç                        | 2.31 s                                                   | 16 MSS és 1.58 vegades més ràpid                     |
| 1% de pèrdua de paquets, rsync sobre el mateix enllaç                        | 2.78 s                                                   | 16 MSS, 1.82 vegades més ràpid                     |
| 1% de pèrdua de paquets, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Amb pèrdues, només `highspeed` és utilitzable           |
| 5% de pèrdua de paquets, 1 / 2 / 4 ports                      | 30 / 59 / 70 Mbps（4.26 / 2.14 / 1.82 s）                | 4 ports és òptim; 1 port ja és més lent que rsync, 3.64 s |
| 1% de pèrdua de paquets, 4 / 8 ports                          | 1.55 s / 1.62 s                                          | 8 ports no aporta cap guany; es mantenen 4 ports             |
| 1% de pèrdua de paquets, paquets de paritat FEC 0 / 1 / 2                | 1.64 s / 3.50 s / 2.50 s; dades en línia 16.7 / 30.5 / 49.7 MB | FEC no aporta cap guany estable; al contrari, la finestra i la redundància el ralentitzen    |

A partir d'això, s'han implementat dos canvis complementaris:

- `PmtudState`, quan es perden 3 paquets grans consecutius i no hi ha cap ACK recent de paquets petits, envia activament un Ping inferior a l'MTU; en rebre un Pong, marca aquest camí com a «assequible per a paquets petits», de manera que el retrocés del forat negre es produeix ràpidament i ja no depèn del trànsit de paquets petits de la capa d'aplicació. Abans de la correcció, 32 MSS feien pujar el retrocés de `mixed_traffic_blackhole` de 0.26 s a uns 3 s; després de la correcció, torna a 0.26 s i `general_loss` tampoc no genera falsos positius.
- La sessió de sincronització de `msync` utilitza 16 MSS, mentre que la biblioteca `mpath-core` manté per defecte IW10, per no afectar els cridants que no fan sincronització. Amb 20 MSS és més ràpid amb 0% de pèrdues（1.41 s）, però amb un 5% de pèrdues empitjora fins a 1.97 s; amb 24 MSS o més, les transferències de 128 KiB queden concentrades en un únic camí. Amb 16 MSS és un 6%/7%/8% més ràpid amb 0/1/5% de pèrdues, i els quatre camins continuen utilitzant-se de manera equilibrada.

FEC també retrocedeix: amb un 1% de pèrdues, 1/2 paquets de paritat multipliquen les dades en línia per 1.8/3.0, però el temps de finalització passa de 1.64 s a 3.50/2.50 s; en el codi actual no hi ha cap interval d'ús estable, per la qual cosa no s'inclou al paràmetre `--fec-parity`, per evitar-ne un ús inadequat.

Conclusió final: `highspeed` + 4 ports + 16 MSS és actualment la combinació més estable; una finestra inicial més gran només ofereix avantatges en enllaços nets, però empitjora quan hi ha pèrdues o transferències petites per múltiples camins. En aquesta ronda s'han implementat la replicabilitat de les proves（un desplegament per executar tota la matriu, aïllament per fallades de cada enllaç, persistència parcial dels resultats i reintents del dimoni rsync）i l'acordament de paquets petits de PMTUD, però no s'ha inclòs el paràmetre FEC.

#### A/B en enllaços reals

Sobre enllaços públics, s'executen alternant clients de 10 MSS i 16 MSS amb el mateix fitxer incompressible de 15.13 MiB, 5 rondes per grup i mantenint la mateixa versió del servidor; es pren `elapsed_ms` del motor de sincronització:

| Enllaç   | Mediana 10 MSS | Mediana 16 MSS | Mitjana geomètrica del parell | Victòries |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Les taxes de pèrdua mesurades en els dos enllaços són respectivament 9–27% i 5–12%, molt superiors al 1% de la simulació; tot i així, 16 MSS és més ràpid en 4 de les 5 rondes, cosa que demostra que el guany no és exclusiu dels enllaços nets. Cada grup té una ronda de retrocés, deguda a la fluctuació de la xarxa pública, sense cap tendència continuada.

#### A/B en direcció de descàrrega n1→c1（2026

Per evitar que mesurar només `push` introdueixi un biaix direccional, es fa una comparativa de descàrrega amb `msync pull` i el daemon d'`rsync` sobre el mateix parell d'amfitrions públics. El servidor n1 disposa d'un corpus de 132 MiB (128 MiB de `rand.bin` incompressible + 1000 fitxers petits de 4 KiB), i el client c1 buida el directori de destinació abans de tornar a descarregar-lo en cada ronda; msync utilitza 4 ports UDP, mentre que rsync un únic canal TCP. Cada grup s'executa alternant 3 rondes i es pren la mediana; el temps cronometrat inclou l'inici del procés i la gravació al disc.

| Escenari                   | Mediana de msync | Mediana de rsync |  Acceleració |           Bytes en línia de msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Descàrrega completa de 132 MiB |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Només 1000 fitxers petits       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Còpia existent, es modifica 1 MiB al remot |    1078 ms |    9860 ms | 9.15x | 1.86 MB（reutilitzant 132.4 MB） |

Tres observacions:

1. La descàrrega completa de fitxers grans se situa de manera estable entorn de 3 vegades; les tres rondes donen 5129 / 4690 / 4846 ms, mentre que rsync dona 13325 / 14611 / 15105 ms, sense cap valor atípic en una sola ronda que domini la conclusió.
2. L'avantatge en fitxers petits prové de la creació de cadenes i de l'indexació per lots: el daemon d'`rsync` ha de tornar a enumerar i negociar fitxer per fitxer en cada ronda, mentre que msync descarrega tot l'arbre de directoris en una única sessió; els 953 ms ja se situen prop del límit inferior de recórrer el directori local i executar 1000 `rename`.
3. Per a un increment d'1 MiB només es transmeten 1.86 MB de bytes en línia, amb `reused_bytes=132414144`, cosa que indica que la reutilització de CDC funciona; tot i que rsync també transmet només els blocs diferents, encara cal fer una comprovació mòbil sobre els 128 MiB, i els 9.5 s es dediquen principalment a la CPU local. Els 1574 ms de la primera ronda són superiors als 1078 / 1048 ms de les dues següents perquè suposen el cost de reconstruir per primera vegada l'índex de blocs; per a l'estat estable cal mirar les dues últimes rondes.

#### Reproducció

```bash
# Matriu orientada amb múltiples amfitrions (un desplegament únic; s'ometen els enllaços fallits i es conserven els resultats parcials)
bun msync/bench/run_matrix.js

# Simulació de netns en un sol node: RTT de 100 ms, 1 % de pèrdua de paquets, 4 ports
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Elements pendents: `s5_inc_mid` de c1→n1 i `s2`–`s5` de sea→n1 no es van completar a causa d'un temps d'espera SSH excedit a l'extrem remès; el rsync de n1→sea és el límit inferior de 30 s de temps d'espera. Aquestes mancances no afecten la conclusió que «msync no és mai més lent que rsync en cap escenari mesurable».
