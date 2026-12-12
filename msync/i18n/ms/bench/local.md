### Gelung balik tempatan

Rangkaian gelung balik tidak mempunyai kependaman rangkaian atau kehilangan paket, dan digunakan untuk memerhati protokol, has, serta beban cakera. Mesin ujian ialah Apple M2 Max (12 teras, 64 GiB), macOS 27.0.1; `msync` dijalankan dalam gelung balik UDP empat port menggunakan `serve` dan `sync`, manakala `rsync 3.5.2` melaksanakan penyalinan direktori tempatan. Setiap kumpulan dijalankan secara berselang-seli sebanyak 5 kali dan nilai median diambil; SHA-256 penuh disemak sebelum dan selepas pemindahan, dan log nyahpepijat dimatikan.

`rsync` untuk pemindahan berperingkat menggunakan `--no-whole-file --modify-window=-1` bagi mengelakkan kegagalan mengesan penulisan semula sub-saat akibat masa pengubahsuaian lalai yang hanya beresolusi saat; `rsync` menggunakan `--delete`, manakala `msync` menggunakan `--no-gitignore` untuk menyelaraskan skop direktori penuh dengan `rsync`.

Penyegerakan penuh:

| Senario          | Bil. fail |   Isipadu data |   msync | rsync -a | Nisbah masa |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Beban campuran fail tunggal |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Fail kecil       |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Repositori kod sumber |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Sumber crate     |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Ingatan puncak:

| Senario          |   msync |   rsync |
| :------------- | ------: | ------: |
| Beban campuran fail tunggal | 568 MiB | 9.2 MiB |
| Fail kecil       |  26 MiB | 9.3 MiB |
| Repositori kod sumber |  74 MiB |  10 MiB |
| Sumber crate     |  85 MiB |  23 MiB |

Penyegerakan berperingkat, dengan 4 KiB diubah dalam fail terbesar; dalam senario fail tunggal, 1 MiB tambahan turut diubah:

| Senario          |        Jumlah perubahan |   msync | rsync -a | Nisbah masa |
| :------------- | ------------: | ------: | -------: | -----: |
| Beban campuran fail tunggal | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Repositori kod sumber |         4 KiB |   78 ms |   129 ms |  1.65x |
| Sumber crate     |         4 KiB |   72 ms |   199 ms |  2.76x |

Dalam senario pemindahan penuh fail tunggal, kadar pemindahan mantap `msync` adalah kira-kira 539 MiB, manakala `rsync` memindahkan 1153 MiB data asal; teks yang boleh dimampatkan mengecil dengan ketara selepas diproses oleh zstd, manakala segmen rawak yang tidak boleh dimampatkan kekal hampir pada saiz asal. Dalam senario berperingkat, `msync` hanya memindahkan ringkasan blok dan blok yang diubah, bersaiz 24 hingga 62 KiB, manakala blok-blok lain diguna semula daripada fail lama di tempatan.

Lebar jalur gelung balik mencukupi dan kependamannya hampir sifar, maka pembinaan semula berperingkat `rsync` pada mesin tempatan sudah cukup pantas, justeru pemindahan berperingkat `msync` dalam senario fail tunggal lebih perlahan daripada `rsync`. Bagi rangkaian awam, kekangan pemindahan berperingkat ialah kependaman pergi-balik, bukan cakera tempatan; dalam keadaan ini, pemindahan berasaskan blok dan penggunaan semula tempatan `msync` lebih berfaedah, seperti yang ditunjukkan oleh data rangkaian awam sebenar dalam bahagian sebelumnya.

Ingatan puncak `msync` lebih tinggi daripada `rsync`, terutamanya disebabkan oleh kolam halaman penerimaan `hio` dan tetingkap dalam transit `mpath`. Buat masa ini, ia disimpan mengikut nilai puncak; pada masa hadapan, ia boleh dikurangkan berdasarkan MTU laluan dan bait dalam transit.

Replikasi:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
