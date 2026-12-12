Panahon ng pagsusuri: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bytes

Yunit ng latency sa talahanayan: `ns`; yunit ng throughput: `MiB/s`.

| Algoritmo              |  Latency |   Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bytes

Yunit ng latency sa talahanayan: `ns`; yunit ng throughput: `MiB/s`.

| Algoritmo              |  Latency |   Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bytes

Yunit ng latency sa talahanayan: `ns`; yunit ng throughput: `MiB/s`.

| Algoritmo              |  Latency |    Throughput |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Paraan ng pagsusuri

Sa bawat iteration, isinasagawa ang in-place seal at open sa mismong buffer, at ini-verify ang haba ng plaintext. Ang `ihash obfs` ay para lamang sa obfuscation at integrity check; ang `AES-128-GCM` ay gumagamit ng independiyenteng implementasyon ng `aes-gcm`; ang `obfs + AEAD-128` at `obfs + AEGIS-128L` ay pinagsasama ang obfuscation header at ang kaukulang AEAD. Ang replay table ng AEGIS ay muling ginagamit sa pagitan ng mga sample, at ang counter ay tumataas sa bawat round.

### Pag-uulit

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
