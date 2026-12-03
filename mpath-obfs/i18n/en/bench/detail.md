Benchmark date: 2026-12-01; Apple M2 Max (12 cores, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bytes

Latency in `ns`, throughput in `MiB/s`.

| Algorithm         | Latency | Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |    17.5 |     3487.5 |
| AES-128-GCM       |    59.3 |     1028.7 |
| obfs + AEAD-128   |    65.3 |      934.1 |
| obfs + AEGIS-128L |   116.2 |      525.3 |

### 512 bytes

Latency in `ns`, throughput in `MiB/s`.

| Algorithm         | Latency | Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |    50.7 |     9627.7 |
| AES-128-GCM       |   229.9 |     2124.0 |
| obfs + AEAD-128   |   244.4 |     1997.9 |
| obfs + AEGIS-128L |   171.1 |     2853.8 |

### 1400 bytes

Latency in `ns`, throughput in `MiB/s`.

| Algorithm         | Latency | Throughput |
| ----------------- | ----: | ------: |
| ihash obfs        |   113.8 |    11735.4 |
| AES-128-GCM       |   630.6 |     2117.4 |
| obfs + AEAD-128   |   654.0 |     2041.6 |
| obfs + AEGIS-128L |   297.5 |     4488.5 |

### Benchmark Method

Each iteration performs an in-place seal followed by open on the same buffer, verifying plaintext length. `ihash obfs` performs only obfuscation and integrity checks; `AES-128-GCM` uses the independent `aes-gcm` implementation; `obfs + AEAD-128` and `obfs + AEGIS-128L` combine the obfuscation header with the corresponding AEAD. The AEGIS replay table is reused across samples, with the counter incrementing each round.

### Reproduction

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
