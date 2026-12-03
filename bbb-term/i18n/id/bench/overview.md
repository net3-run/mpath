Microbenchmark Criterion satu mesin (Apple M2 Max (12 inti, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Throughput parsing VT untuk layar 200×60:

![Throughput parsing terminal bbb-term untuk setiap beban](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

衡Satuan dalam tabel `MiB/s`, semakin besar semakin baik:

| Beban               | Throughput |
| --------------- | -----: |
| SGR berulang        |     1039.1 |
| ASCII murni         |      700.3 |
| Campuran ANSI/UTF-8 |      673.0 |
| Gulir bertubi-tubi  |      507.5 |
| CJK murni           |      315.8 |
| Campuran CJK        |      206.3 |

Diff encoding 19,7 µs, diff decoding 30,4 µs, rendering ANSI 27,5 µs, prediksi penekanan tombol 44,2 ns.
