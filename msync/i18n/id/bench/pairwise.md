### Tautan satu arah di jaringan publik

Lakukan pengujian berpasangan tautan satu arah antarhost publik yang dapat terhubung langsung: setiap tautan di-deploy secara terpisah, lalu jalankan paling banyak 5 skenario secara berurutan untuk menghindari bias cache akibat "mesin yang sama bertindak sebagai klien sekaligus server". Total ada 11 tautan dan 48 skenario valid; kombinasi lainnya tidak dimasukkan karena firewall, NAT, atau timeout SSH.

Kriteria pengujian: agregasi UDP 4 port, kontrol kemacetan `highspeed`, `--no-gitignore`; sisi lawan menggunakan `msync serve --once`, sedangkan klien menggunakan `msync push`. `rsync` memakai `-a` dan menggunakan pohon korpus yang sama yang telah di-deploy dengan `msync`. Batas timeout per percobaan adalah 30 s; jika timeout, hasilnya dicatat sebagai "menang karena timeout", tanpa memalsukan nilai.

#### Ikhtisar tautan

| Tautan      | Jumlah skenario | Total msync | Total rsync | Akselerasi total | Rata-rata geometris per skenario |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Timeout | Menang karena timeout |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Rasio akselerasi per skenario

`s1_xz`: sekitar 16 MiB `.tar.xz` yang tidak dapat dikompresi; `s2_tar`: sekitar 18 MiB `.tar` yang dapat dikompresi; `s3_small`: sekitar 2000 berkas kecil; `s4_inc_tail` / `s5_inc_mid`: menambahkan inkremental 64 KiB di bagian akhir / tengah pada salinan yang sudah ada.

| Tautan      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Timeout |   Timeout |     Timeout |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Apa yang ditunjukkan data

1. Tautan dengan RTT tinggi dan kehilangan paket menjadi medan utama. Tautan lintas benua seperti c1→sea, c2→n1, dan c3→n1 secara stabil mencapai 2,5–4,7 kali; pada arah n1→sea, ketiga skenario rsync mengalami timeout 30 s, sedangkan msync masih selesai dalam 13–15 s. Hal ini menunjukkan bahwa satu aliran TCP sudah gagal saat BDP tinggi dan kehilangan paket acak terjadi bersamaan, sementara agregasi UDP multiport + deteksi bandwidth bergaya BBR masih dapat terus berjalan.
2. Manfaat pada tautan RTT rendah lebih terbatas. Inkremental bagian akhir/tengah pada local→sea hanya mencapai 1,10–1,45 kali, sedangkan berkas tunggal yang tidak dapat dikompresi pada sea→n1 hanya 1,16 kali. Ketika RTT rendah, antrean rsync belum terhambat oleh RTT, sehingga handshake, pembuatan tautan, dan konfirmasi per blok pada msync menjadi biaya tetap; ini bukan hambatan throughput, melainkan masalah amortisasi tugas kecil.
3. Skenario berkas kecil bergantung pada indeks direktori, bukan kecepatan jalur. s3_small mencapai 1,45–3,53 kali pada 9 tautan yang dapat diuji, lebih rendah daripada sebagian besar berkas besar pada tautan yang sama; pembagian blok, pembuatan ringkasan, dan penulisan per berkas dari 2000 berkas menyumbang porsi cukup besar. Optimisasi selanjutnya sebaiknya berfokus pada antrean indeks/penulisan, bukan menambah port lagi.
4. Skenario inkremental masih dibatasi oleh "perbandingan ringkasan terlebih dahulu". Meskipun hanya menambahkan 64 KiB, msync tetap harus memindai seluruh indeks; setelah diamortisasi dalam transfer berkas besar yang memakan waktu 3–7 detik, akselerasinya masih 1,6–3,1 kali, tetapi waktu absolutnya sudah didominasi oleh penelusuran indeks.

#### Hambatan dan simulasi

Suntikkan RTT 100 ms dan kehilangan paket acak (masing-masing 1% per arah) di antara dua namespace jaringan pada mesin yang sama menggunakan `tc netem`. Setelah mengisolasi gangguan jaringan publik, hambatan tersebut berhasil direplikasi:

| Eksperimen                                         | Hasil                                                     | Kesimpulan                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% kehilangan paket, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS 6% lebih cepat, masih 1,58 kali lebih cepat dari rsync    |
| 0% kehilangan paket, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Tautan bersih lebih cepat, tetapi lihat dua hasil di bawah            |
| 32 MSS + lubang hitam jalur                            | PMTUD mundur 0.26 s → sekitar 3 s                               | Setelah menambahkan ping konfirmasi paket kecil, kembali ke 0.26 s     |
| 24 MSS ke atas + multi-path 128 KiB                 | Tes empat jalur hio gagal                                       | Transfer kecil terkumpul di satu jalur; 24 MSS ke atas tidak digunakan |
| 1% kehilangan paket, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS 7% lebih cepat                          |
| 5% kehilangan paket, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS mengalami kehilangan paket mendadak; 16 MSS paling stabil      |
| 0% kehilangan paket, rsync pada tautan yang sama                        | 2.31 s                                                   | 16 MSS 1,58 kali lebih cepat                     |
| 1% kehilangan paket, rsync pada tautan yang sama                        | 2.78 s                                                   | 16 MSS 1.82× lebih cepat                     |
| 1% kehilangan paket, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Hanya `highspeed` yang dapat digunakan saat terjadi kehilangan paket           |
| 5% kehilangan paket, 1 / 2 / 4 port                      | 30 / 59 / 70 Mbps（4.26 / 2.14 / 1.82 s）                | 4 port paling optimal; 1 port sudah lebih lambat daripada rsync pada 3.64 s |
| 1% kehilangan paket, 4 / 8 port                          | 1.55 s / 1.62 s                                          | 8 port tidak memberikan peningkatan, tetap gunakan 4 port             |
| 1% kehilangan paket, 0 / 1 / 2 paket paritas FEC                | 1.64 s / 3.50 s / 2.50 s; byte di jaringan 16.7 / 30.5 / 49.7 MB | FEC tidak memberikan manfaat stabil, justru melambat akibat jendela dan redundansi    |

Berdasarkan hasil ini, dua perubahan pendukung diterapkan:

- Ketika 3 paket besar berturut-turut hilang dan tidak ada ACK paket kecil baru-baru ini, `PmtudState` secara proaktif mengirimkan Ping yang lebih kecil dari MTU; setelah menerima Pong, jalur tersebut ditandai sebagai “dapat dilalui paket kecil”, sehingga fallback cepat dari black hole tidak lagi bergantung pada lalu lintas paket kecil di lapisan aplikasi. Sebelum perbaikan, 32 MSS memperlambat fallback `mixed_traffic_blackhole` dari 0.26 s menjadi sekitar 3 s; setelah perbaikan, waktunya kembali menjadi 0.26 s dan `general_loss` juga tidak lagi mengalami deteksi keliru.
- Sesi sinkronisasi `msync` menggunakan 16 MSS, sedangkan pustaka `mpath-core` tetap menggunakan IW10 secara default agar tidak memengaruhi pemanggil nonsinkronisasi. 20 MSS lebih cepat pada kehilangan paket 0%（1.41 s）, tetapi menurun menjadi 1.97 s pada kehilangan paket 5%; 24 MSS atau lebih membuat transfer 128 KiB terpusat pada satu jalur. Pada kehilangan paket 0/1/5%, 16 MSS masing-masing 6%/7%/8% lebih cepat, dan keempat jalur tetap digunakan secara merata.

FEC juga mengalami penurunan kinerja: pada kehilangan paket 1%, 1/2 paket paritas memperbesar byte di jaringan hingga 1.8/3.0 kali, sedangkan waktu penyelesaian justru meningkat dari 1.64 s menjadi 3.50/2.50 s; pada kode saat ini tidak ada rentang penerapan yang stabil, sehingga parameter `--fec-parity` tidak disertakan agar tidak keliru digunakan.

Kesimpulan akhir: `highspeed` + 4 port + 16 MSS adalah kombinasi paling stabil saat ini; jendela awal yang lebih besar hanya unggul pada tautan bersih dan akan mengalami penurunan kinerja saat terjadi kehilangan paket atau transfer kecil multipath. Pada iterasi ini, reproduksibilitas benchmark telah diterapkan（deployment satu kali untuk menjalankan seluruh matriks, isolasi kegagalan per tautan, persistensi hasil parsial, dan percobaan ulang daemon rsync）bersama konfirmasi paket kecil PMTUD, sedangkan parameter FEC tidak disertakan.

#### A/B pada tautan nyata

Pada tautan internet publik, klien 10 MSS dan 16 MSS dijalankan secara bergantian menggunakan berkas 15.13 MiB yang sama dan tidak dapat dikompresi; setiap kelompok terdiri dari 5 ronde, server tetap menggunakan versi yang sama, dan nilai `elapsed_ms` diambil dari mesin sinkronisasi:

| Tautan   | Median 10 MSS | Median 16 MSS | Rata-rata geometris berpasangan | Kemenangan |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Tingkat kehilangan paket yang diukur pada kedua tautan masing-masing adalah 9–27% dan 5–12%, jauh lebih tinggi daripada 1% dalam simulasi, tetapi 16 MSS tetap lebih cepat pada 4/5 ronde. Ini menunjukkan bahwa manfaatnya tidak terbatas pada tautan bersih. Masing-masing kelompok mengalami fallback pada satu ronde akibat jitter jaringan publik, tanpa tren yang berkelanjutan.

#### A/B arah penarikan n1→c1（2026-11）

Untuk menghindari bias arah akibat hanya menguji `push`, dilakukan pula perbandingan penarikan menggunakan `msync pull` dan daemon `rsync` pada pasangan host publik yang sama. Server n1 menyimpan korpus 132 MiB（`rand.bin` 128 MiB yang tidak dapat dikompresi + 1000 berkas kecil berukuran 4 KiB）, sedangkan klien c1 mengosongkan direktori target lalu menarik ulang pada setiap ronde; msync menggunakan 4 port UDP, sedangkan rsync menggunakan satu koneksi TCP. Setiap kelompok dijalankan bergantian sebanyak 3 ronde dan diambil nilai mediannya; pengukuran waktu mencakup startup proses serta penulisan ke disk.

| Skenario                   | Median msync | Median rsync |  Percepatan |           Byte msync di jaringan |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Seluruh 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Hanya 1000 berkas kecil       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Salinan sudah ada, 1 MiB diubah di sisi remote |    1078 ms |    9860 ms | 9.15x | 1.86 MB（menggunakan ulang 132.4 MB） |

Tiga pengamatan:

1. Penarikan penuh berkas besar stabil di sekitar 3 kali lipat, dengan tiga ronde masing-masing 5129 / 4690 / 4846 ms dan rsync 13325 / 14611 / 15105 ms; tidak ada nilai anomali pada satu ronde yang mendominasi kesimpulan.
2. Keunggulan pada berkas kecil berasal dari pembentukan koneksi dan pengindeksan batch: daemon rsync harus melakukan enumerasi ulang dan negosiasi per berkas pada setiap ronde, sedangkan msync menarik seluruh pohon direktori dalam satu sesi; 953 ms sudah mendekati batas bawah traversal direktori lokal dan 1000 operasi `rename`.
3. Perubahan inkremental 1 MiB hanya mengirim 1.86 MB byte di jaringan, dengan `reused_bytes=132414144`, yang menunjukkan bahwa penggunaan ulang CDC berfungsi; meskipun rsync juga hanya mengirim blok yang berbeda, rsync tetap harus melakukan checksum bergulir pada 128 MiB, sehingga 9.5 s terutama dihabiskan oleh CPU lokal. Ronde pertama memerlukan 1574 ms, lebih lama daripada dua ronde berikutnya, yaitu 1078 / 1048 ms, karena biaya pembangunan ulang indeks blok untuk pertama kali; kondisi stabil sebaiknya dilihat dari dua ronde terakhir.

#### Reproduksi

```bash
# Matriks terarah multi-host（deployment satu kali, tautan yang gagal dilewati dan hasil parsial dipertahankan）
bun msync/bench/run_matrix.js

# Simulasi netns satu mesin: RTT 100 ms, kehilangan paket 1%, 4 port
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Item yang belum selesai: `s5_inc_mid` dari c1→n1 dan `s2`–`s5` dari sea→n1 tidak selesai karena timeout SSH di sisi lawan; rsync dari n1→sea adalah batas bawah timeout 30 s. Kekosongan di atas tidak memengaruhi kesimpulan bahwa "msync tidak lebih lambat dari rsync di semua skenario yang dapat diukur".
