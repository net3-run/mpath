Arviointiaika: 2026-12-01; Apple M2 Max (12 ydintä, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 tavua

Taulukossa viiveen yksikkö on `ns` ja läpäisykyvyn yksikkö `MiB/s`.

| Algoritmi              |  Viive |   Läpäisykyky |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 tavua

Taulukossa viiveen yksikkö on `ns` ja läpäisykyvyn yksikkö `MiB/s`.

| Algoritmi              |  Viive |   Läpäisykyky |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 tavua

Taulukossa viiveen yksikkö on `ns` ja läpäisykyvyn yksikkö `MiB/s`.

| Algoritmi              |  Viive |    Läpäisykyky |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Arviointimenetelmä

Jokaisella iteratiolla suoritetaan seal ja open samalla puskurialueella, ja selkotekstin pituus tarkistetaan. `ihash obfs` vastaa ainoastaan hämärtämisestä ja eheyden tarkistuksesta; `AES-128-GCM` toteutetaan erikseen `aes-gcm`-kirjastolla; `obfs + AEAD-128` ja `obfs + AEGIS-128L` yhdistävät hämärtämispään vastaavaan AEAD:ään. AEGIS:n replay-taulukkoa käytetään uudelleen näytteiden välillä, ja laskuri kasvaa yhdellä jokaisella kierroksella.

### Toistettavuus

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
