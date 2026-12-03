Benchmark date: 2026-12-01; Apple M2 Max (12 cores, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT Parsing

Units in the table are `MiB/s`; higher is better. All inputs are a single frame of a 200×60 screen.

| Workload                            | Throughput |
| --------------------------- | -----: |
| Repeated SGR                        |     1039.1 |
| Pure ASCII                          |      700.3 |
| Mixed ANSI/UTF-8                    |      673.0 |
| Scroll flood                        |      507.5 |
| Pure CJK                            |      315.8 |
| Mixed CJK                           |      206.3 |
| Mixed ANSI/UTF-8 (holding snapshot) |      662.9 |

### Diff & Rendering

Units in the table are `µs`; lower is better.

| Operation                              |  Mean |
| ------------------------ | ----: |
| Diff encoding                          | 19.67 |
| Diff encoding (write to reused buffer) | 19.90 |
| Diff round-trip                        | 51.40 |
| Diff decoding                          | 30.39 |
| ANSI rendering                         | 27.46 |
| Single-cell diff encoding              | 0.419 |
| Single-cell ANSI rendering             | 0.427 |
| Scroll diff encoding                   | 1.383 |
| Scroll ANSI rendering                  | 1.202 |

### Prediction & State Sync

Prediction units in the table are `ns`; all other units are `µs`.

| Benchmark                             |  Mean |
| ---------------------- | ----: |
| Key press prediction                  |  44.2 |
| SSP dictionary diff encoding          | 47.91 |
| SSP fragment reverse reassembly 280 B | 88.01 |

### Benchmark Methodology

VT parsing feeds pre-generated 200×60 frames repeatedly, covering pure ASCII, CJK, SGR, and scroll flood; diff and rendering are measured separately on full-screen and single-cell modifications; prediction measures a single keypress enqueue and local echo; SSP fragments measure 40-frame compression and 280-byte reverse reassembly.

### Reproduction

```sh
cargo bench -p bbb-term --bench term_hotpath
```
