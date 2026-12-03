Czas testu: 2026-12-01; Apple M2 Max (12 rdzeni, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Czas trwania trybów

Jednostka w tabeli: `ns/op` — im mniejsza, tym lepiej.

| Tryb      | Średnia |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |

### Metoda testu

Każdy tryb najpierw przechodzi rozgrzewkę do stanu ustalonych warunków (200 pakietów, RTT 40 ms, obciążenie 1200 bajtów), po czym wykonuje się pomiar: jedno ACK, jedno `decision` i jedno `on_sent_at`. Wszystkie trzy tryby korzystają z tej samej grupy danych wejściowych, co eliminuje odchyłki wynikające z stanu ścieżki i kolejności próbek.

### Reprodukcja

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
