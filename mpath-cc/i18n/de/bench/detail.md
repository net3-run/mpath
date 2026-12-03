Benchmarkzeit: 2026-12-01; Apple M2 Max (12 Kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Laufzeit je Modus

Einheit in der Tabelle: `ns/op`, niedriger ist besser.

| Modus     | Mittelwert |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |

### Benchmark-Methodik

Jeder Modus wird zunächst mit 200 Paketen, 40 ms RTT und 1200 Byte Nutzlast bis zum stationären Zustand vorgewärmt, anschließend werden je ein ACK, ein `decision` und ein `on_sent_at` gemessen. Alle drei Modi verwenden dieselben Eingaben, um Verzerrungen durch Pfadstatus und Sample-Reihenfolge zu vermeiden.

### Reproduktion

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
