Meettijd: 2026-12-01; Apple M2 Max (12 cores, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bytes

In de tabel zijn de eenheden voor latentie `ns` en voor doorvoer `MiB/s`.

| Algoritme              |  Latentie |   Doorvoer |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bytes

In de tabel zijn de eenheden voor latentie `ns` en voor doorvoer `MiB/s`.

| Algoritme              |  Latentie |   Doorvoer |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bytes

In de tabel zijn de eenheden voor latentie `ns` en voor doorvoer `MiB/s`.

| Algoritme              |  Latentie |    Doorvoer |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Testmethode

Bij elke iteratie wordt op dezelfde buffer ter plaatse eerst `seal` en daarna `open` aangeroepen, waarna de lengte van de cleartext wordt geverifieerd. `ihash obfs` voert alleen obfuscatie en integriteitsverificatie uit; `AES-128-GCM` gebruikt een onafhankelijke `aes-gcm`-implementatie; `obfs + AEAD-128` en `obfs + AEGIS-128L` combineren de obfuscatiekop met de bijbehorende AEAD. De replay-tabel van AEGIS wordt tussen samples hergebruikt; de teller wordt elke ronde verhoogd.

### Reproductie

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
