Penanda aras mikro Criterion pada satu mesin (Apple M2 Max (12 teras, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Throughput penghuraian VT pada skrin 200×60:

![Throughput penghuraian terminal bbb-term bagi setiap beban kerja](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Unit dalam jadual ialah `MiB/s`, lebih tinggi lebih baik:

| Beban kerja         | Throughput |
| --------------- | -----: |
| SGR berulang        |     1039.1 |
| ASCII tulen         |      700.3 |
| ANSI/UTF-8 campuran |      673.0 |
| Tatalan skrin       |      507.5 |
| CJK tulen           |      315.8 |
| CJK campuran        |      206.3 |

Pengekodan diff 19.7 µs, penyahkodan diff 30.4 µs, pemaparan ANSI 27.5 µs, ramalan ketukan kekunci 44.2 ns.
