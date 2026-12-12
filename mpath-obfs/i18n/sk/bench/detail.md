Čas testovania: 2026-12-01; Apple M2 Max (12 jadier, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bajtov

Jednotka latencie v tabuľke je `ns`, jednotka priepustnosti je `MiB/s`.

| Algoritmus              |  Latencia |   Priepustnosť |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bajtov

Jednotka latencie v tabuľke je `ns`, jednotka priepustnosti je `MiB/s`.

| Algoritmus              |  Latencia |   Priepustnosť |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bajtov

Jednotka latencie v tabuľke je `ns`, jednotka priepustnosti je `MiB/s`.

| Algoritmus              |  Latencia |    Priepustnosť |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Metóda testovania

Pri každej iterácii sa na rovnakom bufferi na mieste vykoná seal a následne open, pričom sa overí dĺžka otvoreného textu. `ihash obfs` zabezpečuje iba zamaskovanie a overenie integrity; `AES-128-GCM` používa nezávislú implementáciu `aes-gcm`; `obfs + AEAD-128` a `obfs + AEGIS-128L` kombinujú zamaskovanú hlavičku s príslušným AEAD. Replay tabuľka AEGIS sa opätovne používa medzi vzorkami, počítadlo sa v každom kole zvyšuje.

### Reprodukcia

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
