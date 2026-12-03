Tək maşında Criterion mikrobenchmarkı (Apple M2 Max (12 nüvə, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Verilənlər müstəvisinin keçiriciliyi:

![mpath-core verilənlər müstəvisi isti yolunun keçiriciliyi](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Cədvəldə vahid `GiB/s`-dir, nə qədər yüksək olsa, bir o qədər yaxşıdır:

| Yük                                                               | Keçiricilik |
| ------------------------ | ----: |
| Verilənlər çərçivəsi başlığının kodlaşdırılması/dekodlaşdırılması |       19.93 |
| 1 MiB dördyollu sırasız yenidən yığılma                           |        6.99 |
| 4 yolda 5% paket itkisi ilə SACK bərpası                          |        0.75 |

Tək əməliyyat: çərçivə başlığının kodlaşdırılması/dekodlaşdırılması 60.8 ns, ACK kodlaşdırılması/dekodlaşdırılması 104.0 ns; 1k paketlik loopback 1.07 ms (1.07 µs/paket).
