Vrijeme testiranja: 2026-12-01; Apple M2 Max (12 jezgri, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bajta

Jedinica kašnjenja u tablici je `ns`, jedinica protoka je `MiB/s`.

| Algoritam              |  Kašnjenje |   Protok |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bajtova

Jedinica kašnjenja u tablici je `ns`, jedinica protoka je `MiB/s`.

| Algoritam              |  Kašnjenje |   Protok |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bajtova

Jedinica kašnjenja u tablici je `ns`, jedinica protoka je `MiB/s`.

| Algoritam              |  Kašnjenje |    Protok |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Metoda testiranja

U svakoj iteraciji izvodi se seal na mjestu, zatim open u istom baferu, uz provjeru duljine čistog teksta. `ihash obfs` obavlja samo zamagljivanje i provjeru integriteta; `AES-128-GCM` koristi neovisnu implementaciju `aes-gcm`; `obfs + AEAD-128` i `obfs + AEGIS-128L` kombiniraju zaglavlje za zamagljivanje s odgovarajućim AEAD-om. Tablica za ponavljanje AEGIS-a ponovno se koristi među uzorcima, a brojač se povećava svaku rundu.

### Reprodukcija

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
