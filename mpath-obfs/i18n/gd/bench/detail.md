Àm a’ mheasaidh: 2026-12-01; Apple M2 Max (12 cridhe, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bàitean

Anns a’ bhòrd, ’s e `ns` aonad na dàil agus `MiB/s` aonad an truput.

| Algartam          |  Dàil |   Truput |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bàitean

Anns a’ bhòrd, ’s e `ns` aonad na dàil agus `MiB/s` aonad an truput.

| Algartam          |  Dàil |   Truput |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bàitean

Anns a’ bhòrd, ’s e `ns` aonad na dàil agus `MiB/s` aonad an truput.

| Algartam          |  Dàil |    Truput |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Modh measaidh

Anns gach cuairt, thèid seal a dhèanamh agus an uair sin open san àite air an aon bhufair, agus thèid fad an teacsa lom a dhearbhadh. Chan eil `ihash obfs` a’ dèanamh ach doilleireachadh agus dearbhadh slàine; tha `AES-128-GCM` air a chur an gnìomh gu neo-eisimeileach le `aes-gcm`; tha `obfs + AEAD-128` agus `obfs + AEGIS-128L` a’ cothlamadh ceann doillichte leis an AEAD iomchaidh. Tha clàr ath-chluich AEGIS ga ath-chleachdadh eadar na sampallan, agus tha an cunntair ag àrdachadh gach cuairt.

### Ath-riochdachadh

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
