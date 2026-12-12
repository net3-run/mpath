Am anailíse: 2026-12-01; Apple M2 Max (12 chroí, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bait

Aonad moill sa tábla: `ns`; aonad tháirgiúlachta: `MiB/s`.

| Algartam              |  Moill |   Táirgiúlacht |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bait

Aonad moill sa tábla: `ns`; aonad tháirgiúlachta: `MiB/s`.

| Algartam              |  Moill |   Táirgiúlacht |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bait

Aonad moill sa tábla: `ns`; aonad tháirgiúlachta: `MiB/s`.

| Algartam              |  Moill |    Táirgiúlacht |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Modh anailíse

I ngach idirghabháil, déantar seal agus open in-áit ar an mbuf céanna, agus seiceáiltear fad an téacs shoiléir. Ní dhéanann `ihash obfs` ach doiléiriú agus seiceáil iomláine; úsáideann `AES-128-GCM` cur chun cinn neamhspleách `aes-gcm`; comhcheanglaíonn `obfs + AEAD-128` agus `obfs + AEGIS-128L` ceann doiléirithe lena n-AEAD comhfhreagrach. Athúsáidtear tábla athsheinme AEGIS idir samplaí, agus méadaítear an t-imeachtaí i ngach babhta.

### Atáirgeadh

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
