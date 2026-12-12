### Loopback lokal

Tautan loopback tidak memiliki latensi jaringan maupun kehilangan paket, sehingga digunakan untuk mengamati protokol, hashing, dan beban disk. Mesin pengujian adalah Apple M2 Max (12-core, 64 GiB), macOS 27.0.1; `msync` dijalankan dalam loopback UDP empat port menggunakan `serve` dan `sync`, sedangkan `rsync 3.5.2` melakukan penyalinan direktori lokal. Setiap kelompok dijalankan bergantian sebanyak 5 kali dan nilai median diambil, SHA-256 penuh diverifikasi sebelum dan sesudah transfer, serta log debug dinonaktifkan.

`rsync` untuk inkremental menggunakan `--no-whole-file --modify-window=-1` guna menghindari kegagalan mendeteksi penulisan ulang subdetik akibat waktu modifikasi yang secara default hanya beresolusi detik; `rsync` menggunakan `--delete`, sedangkan `msync` menggunakan `--no-gitignore` agar selaras dengan direktori lengkap `rsync`.

Sinkronisasi penuh:

| Skenario           | Jumlah file |   Ukuran data |   msync | rsync -a | Rasio waktu |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Beban campuran satu file |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| File kecil         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Repositori kode sumber       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Sumber crate       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Puncak penggunaan memori:

| Skenario           |   msync |   rsync |
| :------------- | ------: | ------: |
| Beban campuran satu file | 568 MiB | 9.2 MiB |
| File kecil         |  26 MiB | 9.3 MiB |
| Repositori kode sumber       |  74 MiB |  10 MiB |
| Sumber crate       |  85 MiB |  23 MiB |

Sinkronisasi inkremental, dengan menulis ulang 4 KiB pada file terbesar; pada skenario satu file, tambahan 1 MiB juga ditulis ulang:

| Skenario           |        Jumlah perubahan |   msync | rsync -a | Rasio waktu |
| :------------- | ------------: | ------: | -------: | -----: |
| Beban campuran satu file | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Repositori kode sumber       |         4 KiB |   78 ms |   129 ms |  1.65x |
| Sumber crate       |         4 KiB |   72 ms |   199 ms |  2.76x |

Pada skenario satu file penuh, throughput steady-state `msync` sekitar 539 MiB, sedangkan `rsync` mentransfer 1153 MiB data asli; teks yang dapat dikompresi menyusut drastis setelah diproses zstd, sedangkan segmen acak yang tidak dapat dikompresi pada dasarnya tetap berukuran sama. Pada skenario inkremental, `msync` hanya mentransfer ringkasan blok dan blok perubahan berukuran 24 hingga 62 KiB, sedangkan blok lainnya diambil ulang dari file lama di lokal.

Bandwidth loopback mencukupi dan latensinya mendekati nol, sehingga mekanisme rekonstruksi inkremental `rsync` di lokal sudah cukup cepat; oleh karena itu, pada skenario inkremental satu file, `msync` lebih lambat daripada `rsync`. Pada tautan internet publik, hambatan inkremental terletak pada latensi bolak-balik, bukan disk lokal; dalam kondisi ini transfer berbasis blok dan penggunaan ulang lokal `msync` lebih unggul, sebagaimana ditunjukkan data internet publik nyata pada bagian sebelumnya.

Puncak penggunaan memori `msync` lebih tinggi daripada `rsync`, terutama berasal dari pool halaman penerimaan `hio` dan jendela in-transit `mpath`. Saat ini alokasi didasarkan pada nilai puncak, tetapi ke depannya dapat dikencangkan sesuai dengan MTU jalur dan jumlah byte in-transit.

Reproduksi:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
