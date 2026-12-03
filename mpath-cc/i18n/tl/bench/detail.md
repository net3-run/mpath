Petsa ng pagsusuri: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Oraso bawat mode

Ang unit sa talahanayan ay `ns/op`; mas mababa, mas maganda.

| Mode      | Average |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |

### Paraan ng pagsusuri

Bawat mode, una nang i-warm up gamit ang 200 pakete, 40 ms RTT, at 1200-byte payload hanggang sa steady state, bago isukot ang isang ACK, isang `decision`, at isang `on_sent_at`. Ang tatlong mode ay nagbabahagi ng iisang set ng input upang maiwasan ang bias dulot ng route status at pagkakasunod-sunod ng sample.

### Pag-reproduce

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
