Testimisaeg: 2026-12-01; Apple M2 Max (12 tuuma, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 baiti

Tabellisisene viivitus on ühikuga `ns`, läbilaskevõime ühikuga `MiB/s`.

| Algoritm          |  Viivitus |   Läbilaskevõime |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 baiti

Tabellisisene viivitus on ühikuga `ns`, läbilaskevõime ühikuga `MiB/s`.

| Algoritm          |  Viivitus |   Läbilaskevõime |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 baiti

Tabellisisene viivitus on ühikuga `ns`, läbilaskevõime ühikuga `MiB/s`.

| Algoritm          |  Viivitus |    Läbilaskevõime |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Testimeetod

Iga iteratsiooni käigus suletakse ja avatakse sama puhveralal kohapeal ning kontrollitakse selge teksti pikkust. `ihash obfs` teostab ainult segamist ja terviklikkuse kontrolli; `AES-128-GCM` on realiseeritud iseseisvalt `aes-gcm` abil; `obfs + AEAD-128` ja `obfs + AEGIS-128L` ühendavad segatud päised vastavate AEAD-idega. AEGIS-i taasesitustabelit kasutatakse näidiste vahel uuesti ning loendurit suurendatakse igas voorus.

### Taasesitamine

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
