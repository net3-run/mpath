Értékelés időpontja: 2026-12-01; Apple M2 Max (12 mag, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bájt

A táblázatban a késleltetés egysége `ns`, a sávszélességé `MiB/s`.

| Algoritmus        |  Késleltetés |   Sávszélesség |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bájt

A táblázatban a késleltetés egysége `ns`, a sávszélességé `MiB/s`.

| Algoritmus        |  Késleltetés |   Sávszélesség |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bájt

A táblázatban a késleltetés egysége `ns`, a sávszélességé `MiB/s`.

| Algoritmus        |  Késleltetés |    Sávszélesség |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Értékelési módszer

Minden iterációban ugyanazon a puffern végezzük el helyben a seal, majd az open műveletet, és ellenőrizzük a tisztaszöveg hosszát. Az `ihash obfs` kizárólag zavarosítást és integritásellenőrzést végez; az `AES-128-GCM` az `aes-gcm` független megvalósítását használja; az `obfs + AEAD-128` és az `obfs + AEGIS-128L` kombinálja a zavarosító fejet a megfelelő AEAD-mal. Az AEGIS replay-táblázatát a minták között újrahasználjuk, a számláló pedig minden körben növekszik.

### Újraalkotás

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
