Ebaluazio-data: 2026-12-01; Apple M2 Max (12 nukleo, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`。

### 64 byte

Taulako atzerapenaren unitatea `ns` da, eta zabalera-bandaren unitatea `MiB/s`.

| Algoritmoa        |  Atzerapena |  Zabalera-bandak |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 byte

Taulako atzerapenaren unitatea `ns` da, eta zabalera-bandaren unitatea `MiB/s`.

| Algoritmoa        |  Atzerapena |  Zabalera-bandak |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 byte

Taulako atzerapenaren unitatea `ns` da, eta zabalera-bandaren unitatea `MiB/s`.

| Algoritmoa        |  Atzerapena |    Zabalera-bandak |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Balorazio-metodoa

Iterazio bakoitzean, bufferra bera erabiliz, seal egiten da lehenbailehen eta gero open; ondoren, testu argiaren luzera egiaztatzen da. `ihash obfs`-ek nahaspena eta integritate-egiaztapena baino ez ditu egiten; `AES-128-GCM`-ek `aes-gcm` erabiliz gauzatutako implementazio independentea erabiltzen du; `obfs + AEAD-128` eta `obfs + AEGIS-128L` konbinazioek nahaspen-buruak eta dagokien AEAD batzen dituzte. AEGIS-en berrabiarazpen-taula laginen artean berrerabiltzen da, eta zenbatzailea txandaka handitzen da.

### Berregitea

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
