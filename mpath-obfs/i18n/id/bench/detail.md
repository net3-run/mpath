Waktu pengujian: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 byte

Satuan latensi dalam tabel adalah `ns`, satuan throughput adalah `MiB/s`.

| Algoritma           |  Latensi |   Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 byte

Satuan latensi dalam tabel adalah `ns`, satuan throughput adalah `MiB/s`.

| Algoritma           |  Latensi |   Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 byte

Satuan latensi dalam tabel adalah `ns`, satuan throughput adalah `MiB/s`.

| Algoritma           |  Latensi |    Throughput |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Metode pengujian

Setiap iterasi melakukan seal dan open secara in-place pada buffer yang sama, lalu memverifikasi panjang plaintext. `ihash obfs` hanya melakukan obfuscation dan verifikasi integritas; `AES-128-GCM` menggunakan implementasi independen `aes-gcm`; `obfs + AEAD-128` dan `obfs + AEGIS-128L` menggabungkan header obfuscation dengan AEAD yang sesuai. Tabel replay AEGIS digunakan bersama antar sampel, dan counternya bertambah setiap putaran.

### Reproduksi

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
