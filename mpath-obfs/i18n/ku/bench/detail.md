Dema nirxandinê: 2026-12-01; Apple M2 Max (12 navok, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bayt

Di tabloyê de yekeya derengmayînê `ns` e, yekeya lezgîniya veguhastinê `MiB/s` e.

| Algorîtm              |  Derengmayîn |   Lezgîn |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bayt

Di tabloyê de yekeya derengmayînê `ns` e, yekeya lezgîniya veguhastinê `MiB/s` e.

| Algorîtm              |  Derengmayîn |   Lezgîn |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bayt

Di tabloyê de yekeya derengmayînê `ns` e, yekeya lezgîniya veguhastinê `MiB/s` e.

| Algorîtm              |  Derengmayîn |    Lezgîn |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Rêbaza nirxandinê

Di her dubarekirinê de, li ser heman parçeya bîra demkî seal tê kirin û paşê open tê kirin, dirêjahiya metnê zelal tê hevrastkirin. `ihash obfs` tenê tevlihevkirin û kontrola yekparebûnê dike; `AES-128-GCM` bi pêkanîna serbixwe ya `aes-gcm` tê bikaranîn; `obfs + AEAD-128` û `obfs + AEGIS-128L` serê tevlihevkirî bi AEAD-a têkildar re dikombînin. Tabloya dubarekirinê ya AEGIS di navbera nimûneyan de ji nû ve tê bikaranîn, hejmarer di her dorê de zêde dibe.

### Vegerandin

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
