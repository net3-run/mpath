Data evaluării: 2026-12-01; Apple M2 Max (12 nuclee, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Timp de execuție pe mod

Unitatea din tabel: `ns/op`; cu cât mai mic, cu atât mai bine.

| Mod       | Medie |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |

### Metodologie de evaluare

Fiecare mod este preîncălzit până la regim staționar cu 200 de pachete, RTT de 40 ms și sarcină de 1200 de octeți, apoi se măsoară un ACK, o `decision` și un `on_sent_at`. Cele trei moduri folosesc aceeași serie de intrări, pentru a evita abaterile determinate de starea căii și ordinea mostrelor.

### Reproducere

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
