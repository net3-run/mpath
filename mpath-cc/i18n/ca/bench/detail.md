Data d'avaluació: 2026-12-01; Apple M2 Max (12 nuclis, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Temps per mode

L'unitat de la taula és `ns/op`; com més petit, millor.

| Mode      | Mitjana |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |

### Mètode d'avaluació

Cada mode primer s'escalfa fins a l'estat estacionari amb 200 paquets, 40 ms de RTT i 1200 bytes de càrrega; després es mesura una vegada l'ACK, una vegada `decision` i una vegada `on_sent_at`. Els tres modes comparteixen el mateix conjunt d'entrades per evitar biaixos derivats de l'estat de la ruta i de l'ordre de les mostres.

### Reproducció

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
