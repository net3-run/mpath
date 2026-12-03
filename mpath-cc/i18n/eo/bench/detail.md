Testa dato: 2026-12-01; Apple M2 Max (12 kernoj, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Reĝima tempo

La unuo en la tabelo estas `ns/op`; des pli malgranda, des pli bona.

| Reĝimo    | Mezo |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |

### Testa metodo

Ĉiu reĝimo unue varmiĝas ĝis stabila stato per 200 pakoj, 40 ms RTT kaj 1200-bajta ŝarĝo, poste mezuras po unu ACK, po unu `decision` kaj po unu `on_sent_at`. La tri reĝimoj komparas saman eniraron, por eviti deviojn kaŭzitajn de voja stato kaj ordo de provoj.

### Reproduktado

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
