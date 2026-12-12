### Pautan Berarah Rangkaian Awam

Uji pautan berarah secara berpasangan antara hos rangkaian awam yang boleh disambungkan terus: setiap pautan dipasang secara berasingan sekali, kemudian laksanakan sehingga 5 senario secara berurutan bagi mengelakkan sisihan cache akibat "mesin yang sama bertindak sebagai klien dan pelayan secara serentak". Jumlah 11 pautan dan 48 senario yang sah; gabungan lain tidak dimasukkan kerana tembok api, NAT atau masa tamat SSH.

Kaedah ujian: agregasi UDP 4 port, kawalan kesesakan `highspeed`, `--no-gitignore`; hujung lawan ialah `msync serve --once`, manakala klien ialah `msync push`. `rsync` menggunakan `-a` dan menggunakan pokok korpus yang sama yang telah dipasang seperti `msync`. Had masa tamat bagi setiap percubaan ialah 30 s; jika masa tamat, direkodkan sebagai "kemenangan masa tamat" tanpa merangka nilai.

#### Gambaran Keseluruhan Pautan

| Pautan      | Bil. senario | Jumlah msync | Jumlah rsync | Jumlah pecutan | Purata geometri setiap senario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Masa tamat | Kemenangan masa tamat |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Nisbah Pecutan Mengikut Skenario

`s1_xz`: kira-kira 16 MiB fail `.tar.xz` tidak boleh mampat; `s2_tar`: kira-kira 18 MiB fail `.tar` boleh mampat; `s3_small`: kira-kira 2000 fail kecil; `s4_inc_tail` / `s5_inc_mid`: tambah 64 KiB bahagian akhir / pertambahan bahagian tengah pada salinan sedia ada.

| Pautan      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Masa tamat |   Masa tamat |     Masa tamat |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Apa yang Ditunjukkan oleh Data

1. Pautan RTT tinggi dan kehilangan paket merupakan medan utama. Pautan rentas benua seperti c1→sea, c2→n1 dan c3→n1 kekal stabil pada 2.5–4.7 kali ganda; bagi arah n1→sea, ketiga-tiga senario rsync mengalami masa tamat 30 s, manakala msync masih selesai dalam masa 13–15 s, menunjukkan satu sambungan TCP sudah gagal apabila BDP tinggi digabungkan dengan kehilangan paket rawak, namun agregasi UDP berbilang port + pengesanan lebar jalur gaya BBR masih dapat meneruskan penghantaran.
2. Keuntungan pada pautan RTT rendah semakin mengecil. Pertambahan bahagian akhir/tengah bagi local→sea hanya 1.10–1.45 kali ganda, manakala fail tunggal tidak boleh mampat bagi sea→n1 hanya 1.16 kali ganda. Apabila RTT rendah, saluran paip rsync belum lagi tersekat oleh RTT, manakala rundingan, penubuhan pautan dan pengesahan setiap blok msync menjadi kos tetap; ini bukan kekangan daya pemprosesan, sebaliknya masalah pengagihan kos bagi tugasan kecil.
3. Senario fail kecil bergantung pada indeks direktori, bukan kelajuan talian. s3_small pada 9 pautan yang boleh diuji mencatat 1.45–3.53 kali ganda, lebih rendah daripada kebanyakan fail besar pada pautan yang sama; pembahagian blok, penjanaan ringkasan dan penulisan 2000 fail secara berasingan mengambil sebahagian besar masa. Penambahbaikan seterusnya harus memberi keutamaan kepada saluran paip indeks/penulisan, bukannya menambah lagi port.
4. Senario pertambahan masih terikat oleh kekangan "bandingkan ringkasan terlebih dahulu". Walaupun hanya 64 KiB ditambah, msync masih perlu mengimbas keseluruhan indeks; selepas pengagihan kos dalam penghantaran fail besar selama 3–7 saat, pecutan masih 1.6–3.1 kali ganda, tetapi masa mutlak telah didominasi oleh proses telusuran indeks.

#### Kekangan dan Simulasi

Suntik RTT 100 ms dan kehilangan paket rawak (1% bagi setiap arah) menggunakan `tc netem` antara dua ruang nama rangkaian pada mesin yang sama, untuk mengasingkan hingar rangkaian awam dan menghasilkan semula kekangan tersebut:

| Eksperimen                                         | Hasil                                                     | Kesimpulan                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% kehilangan paket, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS 6% lebih pantas, masih 1.58 kali ganda lebih pantas daripada rsync    |
| 0% kehilangan paket, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Pautan bersih lebih pantas, tetapi lihat dua baris di bawah            |
| 32 MSS + lohong hitam laluan                            | Penurunan PMTUD 0.26 s → kira-kira 3 s                               | Selepas menambah ping pengesahan paket kecil, masa kembali kepada 0.26 s     |
| 24 MSS ke atas + pelbagai laluan 128 KiB                 | Ujian empat laluan hio gagal                                       | Penghantaran kecil terperangkap pada satu laluan; 24 MSS ke atas tidak digunakan |
| 1% kehilangan paket, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS 7% lebih pantas                          |
| 5% kehilangan paket, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS mengalami kehilangan paket secara tiba-tiba; 16 MSS paling stabil      |
| 0% kehilangan paket, rsync pautan yang sama                        | 2.31 s                                                   | 16 MSS 1.58 kali ganda lebih pantas                     |
| 1% kehilangan paket, rsync pada pautan yang sama                        | 2.78 s                                                   | 16 MSS 1.82 kali lebih pantas                     |
| 1% kehilangan paket, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Dalam keadaan kehilangan paket, hanya `highspeed` boleh digunakan           |
| 5% kehilangan paket, 1 / 2 / 4 port                      | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | 4 port paling optimum; 1 port sudah lebih perlahan daripada rsync 3.64 s |
| 1% kehilangan paket, 4 / 8 port                          | 1.55 s / 1.62 s                                          | 8 port tiada peningkatan, kekalkan 4 port             |
| 1% kehilangan paket, FEC 0 / 1 / 2 pek pariti                | 1.64 s / 3.50 s / 2.50 s; bait dalam talian 16.7 / 30.5 / 49.7 MB | FEC tiada manfaat stabil, malah diperlahankan oleh tetingkap dan lebihan    |

Daripada ini, dua perubahan sokongan telah dilaksanakan:

- `PmtudState` akan menghantar satu Ping yang lebih kecil daripada MTU secara proaktif apabila 3 paket besar berturut-turut hilang dan tiada ACK paket kecil baru-baru ini; setelah menerima Pong, laluan tersebut ditandakan sebagai "paket kecil boleh dicapai", supaya pengunduran lubang hitam dapat dipulihkan dengan cepat tanpa lagi bergantung pada trafik paket kecil lapisan aplikasi. Sebelum pembaikan, 32 MSS melambatkan pengunduran `mixed_traffic_blackhole` daripada 0.26 s kepada kira-kira 3 s; selepas pembaikan, ia kembali kepada 0.26 s, dan `general_loss` juga tidak akan membuat penilaian salah.
- Sesi penyegerakan `msync` menggunakan 16 MSS, manakala pustaka `mpath-core` secara lalai masih mengekalkan IW10 untuk mengelakkan kesan terhadap pemanggil yang tidak disegerakkan. 20 MSS lebih pantas pada 0% kehilangan paket (1.41 s), tetapi merosot kepada 1.97 s pada 5% kehilangan paket; 24 MSS ke atas akan menyebabkan pemindahan 128 KiB terhimpit pada satu laluan. 16 MSS masing-masing 6%/7%/8% lebih pantas pada 0/1/5% kehilangan paket, dan keempat-empat laluan masih digunakan secara seimbang.

FEC juga mengalami pengunduran: pada 1% kehilangan paket, 1/2 pek pariti meningkatkan bait dalam talian kepada 1.8/3.0 kali ganda, tetapi masa penyelesaian sebaliknya meningkat daripada 1.64 s kepada 3.50/2.50 s; dalam kod semasa, tiada julat penggunaan yang stabil, jadi ia tidak dimasukkan ke dalam parameter `--fec-parity` untuk mengelakkan penggunaan yang salah.

Kesimpulan akhir: `highspeed` + 4 port + 16 MSS ialah gabungan paling stabil pada masa ini; tetingkap awal yang lebih besar hanya unggul pada pautan bersih, tetapi akan merosot apabila menghadapi kehilangan paket atau pemindahan kecil berbilang laluan. Pusingan ini melaksanakan kebolehulangan penanda aras (satu kali penggunaan untuk menjalankan semua matriks, pengasingan kegagalan setiap pautan, pemeliharaan sebahagian hasil, dan percubaan semula daemon rsync) serta pengesahan paket kecil PMTUD, tetapi tidak memasukkan parameter FEC.

#### Pautan sebenar A/B

Pada pautan awam, klien 10 MSS dan 16 MSS dijalankan secara bergilir menggunakan fail 15.13 MiB yang tidak boleh dimampatkan yang sama, setiap kumpulan 5 pusingan, dengan pelayan mengekalkan versi yang sama, dan mengambil `elapsed_ms` enjin penyegerakan:

| Pautan   | Median 10 MSS | Median 16 MSS | Purata geometri berpasangan | Kemenangan |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Kadar kehilangan paket terukur pada kedua-dua pautan masing-masing ialah 9–27% dan 5–12%, jauh lebih tinggi daripada 1% dalam simulasi, tetapi 16 MSS masih lebih pantas dalam 4/5 pusingan, menunjukkan manfaatnya bukan eksklusif untuk pautan bersih. Setiap kumpulan mengalami satu pengunduran, yang disebabkan oleh turun naik pautan awam dan tiada trend berterusan.

#### Arah muat turun n1→c1 A/B (2026-11)

Untuk mengelakkan bias arah akibat hanya menguji `push`, `msync pull` dan daemon `rsync` juga digunakan untuk membuat perbandingan muat turun pada pasangan hos awam yang sama. Pelayan n1 menyimpan 132 MiB data (128 MiB `rand.bin` yang tidak boleh dimampatkan + 1000 fail kecil 4 KiB), manakala klien c1 mengosongkan direktori sasaran dan memuat turun semula setiap pusingan; msync menggunakan 4 port UDP, manakala rsync menggunakan satu laluan TCP. Setiap kumpulan dijalankan 3 pusingan secara bergilir, dengan median diambil, dan masa termasuk permulaan proses serta penulisan ke cakera.

| Senario                   | Median msync | Median rsync |  Pecutan |           Bait dalam talian msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Muat turun penuh 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Hanya 1000 fail kecil       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Salinan sedia ada, bahagian jauh diubah 1 MiB |    1078 ms |    9860 ms | 9.15x | 1.86 MB (menggunakan semula 132.4 MB) |

Tiga pemerhatian:

1. Muat turun penuh fail besar stabil pada sekitar 3 kali ganda, dengan tiga pusingan masing-masing 5129 / 4690 / 4846 ms, manakala rsync ialah 13325 / 14611 / 15105 ms; tiada nilai luar biasa dalam satu pusingan yang mendominasi kesimpulan.
2. Kelebihan fail kecil berpunca daripada pembinaan pautan dan pengindeksan secara berkelompok: daemon rsync perlu menyenaraikan semula dan berunding bagi setiap fail setiap pusingan, manakala msync menarik keseluruhan struktur direktori dalam satu sesi; 953 ms sudah menghampiri had bawah untuk menelusuri direktori tempatan dan 1000 kali `rename`.
3. Peningkatan 1 MiB hanya memindahkan 1.86 MB bait dalam talian, dengan `reused_bytes=132414144`, menunjukkan penggunaan semula CDC berkesan; walaupun rsync juga hanya memindahkan blok yang berbeza, ia masih perlu melakukan pengesahan bergulir pada 128 MiB, dan 9.5 s tersebut kebanyakannya dihabiskan pada CPU tempatan. Pusingan pertama 1574 ms lebih tinggi daripada dua pusingan berikutnya 1078 / 1048 ms, disebabkan oleh kos pembinaan indeks blok buat kali pertama; keadaan stabil harus dilihat pada dua pusingan terakhir.

#### Kebolehulangan

```bash
# Matriks berarah berbilang hos (satu kali penggunaan, langkau pautan yang gagal dan kekalkan sebahagian hasil)
bun msync/bench/run_matrix.js

# Simulasi netns tunggal: RTT 100 ms, kehilangan paket 1%, 4 port
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Item belum selesai: `s5_inc_mid` dari c1→n1, `s2`–`s5` dari sea→n1 tidak selesai dijalankan kerana SSH di hujung seberang tamat masa; rsync dari n1→sea pada had bawah tamat masa 30 s. Kekosongan ini tidak menjejaskan kesimpulan bahawa "msync dalam semua senario yang boleh diukur tidak lebih perlahan daripada rsync".
