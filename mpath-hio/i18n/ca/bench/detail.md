### Comparativa local d'extrem a extrem

Entorn de prova: Apple M2 Max (12 nuclis, 64 GiB), macOS aarch64; paritat `0x325c8c49406cb3d4`.

#### Rendiment del flux

La unitat de la taula és `MiB/s`; com més gran sigui el valor, millor. El factor relatiu és la implementació actual dividida per la implementació de referència corresponent:

| Implementació  | stream | Relatiu a mpath | Relatiu a tcp | Relatiu a quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latència d'anada i tornada

La unitat de la taula és `µs`; com més petit sigui el valor, millor:

| Implementació  | P50 | P95 | Relatiu a mpath P50 | Relatiu a mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Comanda per reproduir els resultats:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Dades originals: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Camins interns de via ràpida

Data de la prova: 2026-12-01; Apple M2 Max (12 nuclis, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Còpia zero i piscina de pàgines

La unitat de latència de la taula és `ns` i la de rendiment, `GiB/s`.

| Camí                    |   Latència |  Rendiment |
| ----------------------- | -----: | ----: |
| Compartició GRO sense còpia, 44 trams    |  187.2 | 302.0 |
| Còpia GRO, 44 trams          | 1590.4 |  35.6 |
| Piscina de pàgines seal/open, 1380 B   |  183.6 |   7.0 |
| Còpia en heap seal/open, 1380 B |  179.3 |   7.2 |

El rendiment de GRO es calcula segons el nombre de bytes tallats o copiats, sense incloure el processament posterior del protocol; tant el camí de la piscina de pàgines com el del heap inclouen una operació seal/open completa.

#### Rodes temporitzades

La unitat del temps total de la taula és `ns`; el temps per sessió es calcula repartint-lo equitativament entre les sessions.

| Nombre de sessions |    Temps total | Per sessió |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP i TCP

La unitat de latència de la taula és `µs` i la de rendiment, `MiB/s`.

| Referència                 |  Latència |  Rendiment |
| -------------------- | ----: | ----: |
| UDP, transmissió i recepció en lots de 64×1380 | 352.0 | 239.3 |
| TCP, anada i tornada en bucle, 1380 B  |  37.2 |  70.8 |

#### Mètode de prova

El camí compartit de GRO només talla paquets superiors de 44 trams, mentre que el camí de còpia copia la mateixa quantitat de bytes; tant el camí de la piscina de pàgines com el del heap completen una operació seal/open de 1380 bytes. La prova de UDP envia 64 datagrames de 1380 bytes en cada ronda i els recupera tots; la prova de TCP completa una anada i tornada en una connexió de bucle; les rodes temporitzades executen una vegada una operació upsert i un escaneig d'expiració amb 1, 64, 1024 i 10000 sessions.

#### Reproducció

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
