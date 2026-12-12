Toetsingstyd: 2026-12-01; Apple M2 Max (12 kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 grepe

Die vertragingseenheid in die tabel is `ns`, en die deurspoedeenheid is `MiB/s`.

| Algoritme              |  Vertraging |   Deurspoed |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 grepe

Die vertragingseenheid in die tabel is `ns`, en die deurspoedeenheid is `MiB/s`.

| Algoritme              |  Vertraging |   Deurspoed |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 grepe

Die vertragingseenheid in die tabel is `ns`, en die deurspoedeenheid is `MiB/s`.

| Algoritme              |  Vertraging |    Deurspoed |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Toetsmetode

Met elke iterasie word `seal` en `open` ter plekke op dieselfde buffer uitgevoer, waarna die lengte van die klarteks gevalideer word. `ihash obfs` voer slegs verwarmering en integriteitsvalidering uit; `AES-128-GCM` gebruik 'n onafhanklike `aes-gcm`-implementering; `obfs + AEAD-128` en `obfs + AEGIS-128L` kombineer die verwarmeringskop met die ooreenstemmende AEAD. Die AEGIS-herhalingstabel word tussen monsters hergebruik, en die teller word met elke ronde verhoog.

### Herhaling

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
