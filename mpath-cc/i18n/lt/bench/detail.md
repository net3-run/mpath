Testavimo laikas: 2026-12-01; Apple M2 Max (12 branduolių, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Režimo trukmė

Lenteles vienetai: `ns/op` – kuo mažesnis, tuo geriau.

| Režimas   | Vidurkis |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |

### Testavimo metodika

Kiekvienas režimas pirmiausia įšyla iki stabilios būsenos: 200 paketų, 40 ms RTT, 1200 baitų našla; po to matuojamas vienas ACK, vienas `decision` ir vienas `on_sent_at`. Visi trys režimai dalijasi ta pačia įvesties grupe, kad būtų išvengta kelio būsenos ir pavyzdžių tvarkos sukeltos paklodos.

### Atkartojimas

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
