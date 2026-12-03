Am tástála: 2026-12-01; Apple M2 Max (12 choilíonn, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Am na gcléim

Aonad an tábla: `ns/op`; is fearr níos lú.

| Cleim     | Meánluas |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |

### Modh tástála

Teastaíonn 200 phacáiste, RTT 40 ms agus lód 1200 bheart chun gach cleim a theasú go dtí staid chobhsaí, ansin tomhaistear ACK amháin, `decision` amháin agus `on_sent_at` amháin. Roinneann na trí chleim an aon ghrua ionchuir chun mianbhreath a sheachaint ó staid an tsloinne agus ón eagar na samplaí.

### Athchruthaíocht

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
