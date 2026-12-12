Masa penilaian: 2026-12-01; Apple M2 Max (12 teras, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bait

Unit kependaman dalam jadual ialah `ns`, unit daya pemprosesan ialah `MiB/s`.

| Algoritma              |  Kependaman |   Daya pemprosesan |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bait

Unit kependaman dalam jadual ialah `ns`, unit daya pemprosesan ialah `MiB/s`.

| Algoritma              |  Kependaman |   Daya pemprosesan |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bait

Unit kependaman dalam jadual ialah `ns`, unit daya pemprosesan ialah `MiB/s`.

| Algoritma              |  Kependaman |    Daya pemprosesan |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Kaedah penilaian

Setiap lelaran melakukan seal dan open secara setempat pada penimbal yang sama, kemudian mengesahkan panjang teks biasa. `ihash obfs` hanya melakukan pengaburan dan pengesahan integriti; `AES-128-GCM` menggunakan pelaksanaan bebas `aes-gcm`; `obfs + AEAD-128` dan `obfs + AEGIS-128L` menggabungkan pengepala pengaburan dengan AEAD yang sepadan. Jadual main semula AEGIS digunakan semula antara sampel, dan pembilang ditambah satu setiap pusingan.

### Reproduksi

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
