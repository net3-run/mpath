Ebaluazio-data：2026-12-01；Apple M2 Max（12 nukleo，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### Moduen denbora

Taulako unitatea `ns/op` da; zenbat eta txikiagoa, oraindik hobea.

| Modua     | Batez bestekoa |
| --------- | ---: |
| Highspeed |           83.1 |
| Smooth    |           54.5 |
| Balanced  |           45.2 |

### Ebaluazio-metodoa

Modu bakoitzeko, lehenengo 200 pakete, 40 ms RTT eta 1200 byte-ko kargarekin beroktu egiten da, egoera egonkorrera iritsi arte; gero, ACK bat, `decision` bat eta `on_sent_at` bat neurtzen dira. Modu hiruak sarrera-multzo berean partekatzen dute, bide-egoerak eta lagin-ordenaek ekarri ditzaketen desbideraketak saihesteko.

### Errepikaketa

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
