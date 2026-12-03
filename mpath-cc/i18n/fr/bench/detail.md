Date d'évaluation : 2026-12-01 ; Apple M2 Max (12 cœurs, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Temps par mode

Unité dans le tableau : `ns/op`, plus c'est bas, mieux c'est.

| Mode      | Moyenne |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |

### Méthode d'évaluation

Chaque mode est d'abord préchauffé jusqu'à l'état stationnaire avec 200 paquets, un RTT de 40 ms et une charge de 1 200 octets, puis on mesure un ACK, un `decision` et un `on_sent_at`. Les trois modes partagent le même ensemble d'entrées, afin d'éviter les biais liés à l'état des chemins et à l'ordre des échantillons.

### Reproduction

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
