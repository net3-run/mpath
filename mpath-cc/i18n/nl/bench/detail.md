Benchmark uitgevoerd op: 2026-12-01; Apple M2 Max (12 kernen, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Tijdsduur per modus

Eenheid in de tabel: `ns/op`; hoe kleiner, hoe beter.

| Modus     | Gemiddelde |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |

### Meetmethode

Elke modus wordt eerst opgewarmd naar de stationaire toestand met 200 pakketten, 40 ms RTT en een payload van 1200 bytes, waarna één ACK, één `decision` en één `on_sent_at` wordt gemeten. De drie modi delen dezelfde invoerset om afwijkingen door padstatus en monsterorde te voorkomen.

### Reproductie

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
