### Mahalliy qayta aylanish

Qayta aylanish kanalida tarmoq kechikishi va paket yoʻqotilishi yoʻq; u protokol, xesh va disk xarajatlarini kuzatish uchun ishlatiladi. Sinov qurilmasi — Apple M2 Max (12 yadro, 64 GiB), macOS 27.0.1; `msync` `serve` va `sync` orqali toʻrt portli UDP qayta aylanishida ishlaydi, `rsync 3.5.2` esa mahalliy katalogni nusxalaydi. Har bir guruh 5 marta navbatma-navbat ishga tushirilib, median qiymat olinadi; uzatishdan oldin va keyin toʻliq SHA-256 tekshiriladi, debug loglar oʻchiriladi.

`rsync` inkremental uzatishda `--no-whole-file --modify-window=-1` dan foydalanadi, bu standart soniyalik oʻzgarish vaqti subsoniyalik oʻzgarishni sezmay qolishining oldini oladi; `rsync` `--delete` dan, `msync` esa `--no-gitignore` dan foydalanib, `rsync` bilan toʻliq katalogni moslashtiradi.

Toʻliq sinxronlashtirish:

| Senariy           | Fayllar soni |   Maʼlumot hajmi |   msync | rsync -a | Vaqt nisbati |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Bitta fayl aralash yuklamasi |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Kichik fayllar         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Manba kod ombori       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| crate manbasi       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Eng yuqori xotira:

| Senariy           |   msync |   rsync |
| :------------- | ------: | ------: |
| Bitta fayl aralash yuklamasi | 568 MiB | 9.2 MiB |
| Kichik fayllar         |  26 MiB | 9.3 MiB |
| Manba kod ombori       |  74 MiB |  10 MiB |
| crate manbasi       |  85 MiB |  23 MiB |

Inkremental sinxronlashtirish, eng katta faylning 4 KiB qismi oʻzgartiriladi, bitta faylli senariyda yana 1 MiB oʻzgartiriladi:

| Senariy           |        Oʻzgarish hajmi |   msync | rsync -a | Vaqt nisbati |
| :------------- | ------------: | ------: | -------: | -----: |
| Bitta fayl aralash yuklamasi | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Manba kod ombori       |         4 KiB |   78 ms |   129 ms |  1.65x |
| crate manbasi       |         4 KiB |   72 ms |   199 ms |  2.76x |

Bitta faylli toʻliq sinxronlashtirish senariyda `msync` ning barqaror holatdagi uzatish hajmi taxminan 539 MiB, `rsync` esa 1153 MiB dastlabki maʼlumotni uzatadi; siqiladigan matnlar zstd orqali sezilarli kichrayadi, siqilmaydigan tasodifiy segmentlar esa asosan oʻz hajmini saqlaydi. Inkremental senariyda `msync` faqat 24 dan 62 KiB gacha boʻlgan blok xulosalari va oʻzgarish bloklarini uzatadi, qolgan bloklar mahalliy eski fayldan qayta ishlatiladi.

Qayta aylanish kanalining oʻtkazuvchanlik qobiliyati yetarli va kechikish nolga yaqin, `rsync` ning mahalliy inkremental qayta qurishi allaqachon yetarlicha tez, shu sababli bitta faylli inkremental uzatishda `msync` `rsync` dan sekinroq. Ochiq internet kanalida inkremental uzatishning asosiy cheklovi mahalliy disk emas, balki borish-qaytish kechikishidir; bunda `msync` ning blok boʻyicha uzatishi va mahalliy qayta ishlatishi ustunroq, yuqoridagi haqiqiy ochiq internet maʼlumotlariga qarang.

`msync` ning eng yuqori xotira isteʼmoli `rsync` dan yuqori, bu asosan `hio` ning qabul qilish sahifalari jamgʻarmasi va `mpath` ning yoʻldagi oynasi hisobiga. Hozircha eng yuqori qiymat asosida saqlanadi, keyinchalik yoʻl MTU va yoʻldagi baytlar miqdoriga qarab kamaytirilishi mumkin.

Qayta yaratish:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
