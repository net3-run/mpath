Petsa ng pagsusuri: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Pagsusuri ng VT

Ang unit sa talahanayan ay `MiB/s`, mas malaki mas maganda; lahat ng input ay isang frame ng 200×60 screen.

| Load                                     | Throughput |
| --------------------------- | -----: |
| Repetitive SGR                           |     1039.1 |
| Pure ASCII                               |      700.3 |
| Mixed ANSI/UTF-8                         |      673.0 |
| Scroll refresh                           |      507.5 |
| Pure CJK                                 |      315.8 |
| Mixed CJK                                |      206.3 |
| Mixed ANSI/UTF-8 (nag-ihold ng snapshot) |      662.9 |

### Diff at Rendering

Ang unit sa talahanayan ay `µs`, mas maliit mas maganda.

| Operasyon                                 | Average |
| ------------------------ | ----: |
| Diff encoding                             |   19.67 |
| Diff encoding (pagsulat sa reused buffer) |   19.90 |
| Diff round-trip                           |   51.40 |
| Diff decoding                             |   30.39 |
| ANSI rendering                            |   27.46 |
| Single-cell diff encoding                 |   0.419 |
| Single-cell ANSI rendering                |   0.427 |
| Scroll diff encoding                      |   1.383 |
| Scroll ANSI rendering                     |   1.202 |

### Prediction at State Sync

Ang unit ng prediction sa talahanayan ay `ns`, ang iba pang unit ay `µs`.

| Baseline                              | Average |
| ---------------------- | ----: |
| Keypress prediction                   |    44.2 |
| SSP dict diff encoding                |   47.91 |
| SSP fragment reverse reassembly 280 B |   88.01 |

### Paraan ng Pagsusuri

Ang VT parsing ay paulit-lit na nag-a-feed ng pre-generated na 200×60 frame, sumasaklaw sa pure ASCII, CJK, SGR, at scroll refresh; sinukat nang hiwalay ang diff at rendering sa buong screen at single-cell na pagbabago; sinukat ng prediction ang isang keypress enqueue at local echo; sinukat ng SSP fragment ang 40-frame compression at 280-byte na reverse reassembly.

### Pagpapareproduhi

```sh
cargo bench -p bbb-term --bench term_hotpath
```
