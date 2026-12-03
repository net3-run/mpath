Toetstyd: 2026-12-01; Apple M2 Max (12 kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Tydsduur per modus

Eenhede in die tabel `ns/op`, hoe laer, hoe beter.

| Modus     | Gemiddeld |
| --------- | ---: |
| Highspeed |      83.1 |
| Smooth    |      54.5 |
| Balanced  |      45.2 |

### Toetsmetode

Elke modus word eers met 200 pakkies, 40 ms RTT en 'n 1200-bai belasting opgewarm tot 'n stabiele toestand; dan word een ACK, een `decision` en een `on_sent_at` gemoen. Die drie modusse deel dieselfde indata om afwykings van padder en monsterorde te vermy.

### Reproduksie

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
