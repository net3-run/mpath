Microbenchmark Criterion mesin tunggal (Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Setiap sampel menyelesaikan satu enqueue ACK, satu keputusan pengiriman, dan satu timestamp pengiriman:

![mpath-cc latensi keputusan tunggal per mode kongesti](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Satuan dalam tabel `ns/op`, semakin kecil semakin baik:

| Mode      | Rata-rata |
| --------- | ---: |
| Highspeed |      83.1 |
| Smooth    |      54.5 |
| Balanced  |      45.2 |
