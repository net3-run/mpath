Waktu pengujian: 2026-12-01; Apple M2 Max (12 inti, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Waktu Eksekusi per Mode

Satuan dalam tabel adalah `ns/op`, semakin kecil semakin baik.

| Mode      | Rata-rata |
| --------- | ---: |
| Highspeed |      83.1 |
| Smooth    |      54.5 |
| Balanced  |      45.2 |

### Metode Pengujian

Setiap mode terlebih dahulu dipanaskan hingga mencapai kondisi stabil dengan 200 paket, RTT 40 ms, dan payload 1200 byte, kemudian diukur satu ACK, satu `decision`, dan satu `on_sent_at`. Ketiga mode menggunakan kumpulan input yang sama untuk menghindari bias akibat status jalur dan urutan sampel.

### Reproduksi

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
