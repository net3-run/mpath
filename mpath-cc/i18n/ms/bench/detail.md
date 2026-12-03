Masa penilaian: 2026-12-01; Apple M2 Max (12 teras, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Masa setiap corak

Unit dalam jadual `ns/op`, semakin kecil semakin baik.

| Corak     | Purata |
| --------- | ---: |
| Highspeed |   83.1 |
| Smooth    |   54.5 |
| Balanced  |   45.2 |

### Kaedah penilai

Setiap corak dihangatkan dahulu dengan 200 pakej, RTT 40 ms, dan beban 1200 bait sehingga keadaan stabil, kemudian mengukur sekali ACK, sekali `decision`, dan sekali `on_sent_at`. Tiga corak berkongsi set input yang sama untuk mengelakkan penyimpangan akibat keadaan laluan dan urutan sampel.

### Penghasilan semula

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
