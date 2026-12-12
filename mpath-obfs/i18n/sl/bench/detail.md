Čas testiranja: 2026-12-01; Apple M2 Max (12 jeder, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bajtov

Zakasnitev v tabeli je v enotah `ns`, pretočnost v enotah `MiB/s`.

| Algoritem              |  Zakasnitev |   Pretočnost |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bajtov

Zakasnitev v tabeli je v enotah `ns`, pretočnost v enotah `MiB/s`.

| Algoritem              |  Zakasnitev |   Pretočnost |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bajtov

Zakasnitev v tabeli je v enotah `ns`, pretočnost v enotah `MiB/s`.

| Algoritem              |  Zakasnitev |    Pretočnost |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Metoda testiranja

Vsaka iteracija na istem predpomnilniku izvaja zapiranje (seal) in odpiranje (open) ter preveri dolžino jasnega besedila. `ihash obfs` izvaja le zamaskiranje in preverjanje celovitosti; `AES-128-GCM` uporablja samostojno implementacijo `aes-gcm`; `obfs + AEAD-128` in `obfs + AEGIS-128L` združujeta zamaskirano glavo z ustreznim AEAD-jem. Tabela za predvajanje pri AEGIS-u se med vzorci ponovno uporablja, števec pa se poveča v vsakem krogu.

### Reprodukcija

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
