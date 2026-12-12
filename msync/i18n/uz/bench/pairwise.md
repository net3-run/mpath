### Ommaviy internetdagi yoʻnaltirilgan kanallar

Bevosita ulanish mumkin boʻlgan ommaviy internet xostlari oʻrtasida yoʻnaltirilgan kanallar boʻyicha juft-juft sinovlar oʻtkaziladi: har bir kanal alohida bir marta joylashtiriladi, soʻngra ketma-ket koʻpi bilan 5 ta ssenariy ishga tushiriladi, bu “bir xil mashina bir vaqtning oʻzida ham mijoz, ham server boʻlib qolishi”dan kelib chiqadigan kesh ogʻishlarining oldini oladi. Jami 11 ta kanal va 48 ta amaldagi ssenariy bor; qolgan kombinatsiyalar faervol, NAT yoki SSH timeouti sababli kiritilmagan.

Sinov mezoni: 4 portli UDP agregatsiyasi, `highspeed` tirbandlik nazorati, `--no-gitignore`; qarshi tomon `msync serve --once`, mijoz esa `msync push`. `rsync` uchun `-a` ishlatiladi va u `msync` bilan bir xil, allaqachon joylashtirilgan korpus daraxtidan foydalanadi. Bitta urinish uchun timeout chegarasi 30 s, timeout “timeout gʻalabasi” deb qayd etiladi, qiymatlar soxtalashtirilmaydi.

#### Kanallar umumiy koʻrinishi

| Kanal      | Ssenariylar soni | msync jami | rsync jami | Jami tezlashuv | Har bir ssenariy boʻyicha geometrik oʻrtacha |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       timeout | timeout gʻalabasi |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Ssenariylar boʻyicha tezlashuv nisbati

`s1_xz`: taxminan 16 MiB siqilmaydigan `.tar.xz`; `s2_tar`: taxminan 18 MiB siqiladigan `.tar`; `s3_small`: taxminan 2000 ta kichik fayl; `s4_inc_tail` / `s5_inc_mid`: mavjud nusxaga 64 KiB oxirgi / oʻrta qismdan qoʻshimcha.

| Kanal      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  timeout |   timeout |     timeout |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Maʼlumotlar nimani koʻrsatadi

1. Yuqori RTT va paket yoʻqotishli kanallar asosiy maydon hisoblanadi. c1→sea, c2→n1, c3→n1 kabi qitʼalararo kanallar barqaror 2.5–4.7 barobarni tashkil etadi; n1→sea yoʻnalishida rsync uchun uchta ssenariyning barchasi 30 s timeoutga uchradi, msync esa 13–15 s ichida yakunlandi. Bu bitta TCP ulanish yuqori BDP va tasodifiy paket yoʻqotish birgalikda kelganda ishlamay qolishini, koʻp portli UDP agregatsiyasi + BBR uslubidagi oʻtkazish qobiliyatini aniqlash esa baribir ilgarilay olishini koʻrsatadi.
2. Past RTT kanallarda foyda torayadi. local→sea dagi oxirgi/oʻrta qism qoʻshimchalari faqat 1.10–1.45 barobar, sea→n1 dagi siqilmaydigan bitta fayl 1.16 barobar. RTT past boʻlganda rsync konveyeri hali RTT bilan toʻxtatilmagan, msync ning qoʻl berish, ulanish oʻrnatish va har bir blokni tasdiqlash doimiy xarajatga aylanadi; bu oʻtkazish qobiliyati cheklovi emas, balki kichik vazifalar xarajatlarini taqsimlash masalasidir.
3. Kichik fayllar ssenariysi katalog indeksiga bogʻliq, kanal tezligiga emas. s3_small sinovdan oʻtkazish mumkin boʻlgan 9 ta kanalda 1.45–3.53 barobarni tashkil etdi, bu aksariyat kanallardagi katta fayllar natijasidan past; 2000 ta faylni bloklarga ajratish, xulosa hisoblash va har bir faylni diskka yozish sezilarli ulushni egallaydi, keyingi optimallashtirishda portlar sonini yana oshirish emas, balki indekslash/diskka yozish konveyeriga ustuvor qarash kerak.
4. Qoʻshimcha maʼlumot ssenariylari hali ham “avval xulosalarni solishtirish” cheklovi ostida. Faqat 64 KiB qoʻshilganda ham msync butun indeksni skanerlashi kerak; 3–7 soniyalik katta fayl uzatishda taqsimlanganda ham 1.6–3.1 barobar saqlanadi, ammo mutlaq vaqtni indeksni aylanib chiqish boshqaradi.

#### Toʻsiqlar va simulyatsiya

Bitta mashinadagi ikkita tarmoq namespace oʻrtasida `tc netem` yordamida 100 ms RTT va tasodifiy paket yoʻqotish (har bir yoʻnalishda 1% dan) kiritildi, ommaviy internet shovqinini ajratib, toʻsiq qayta yaratildi:

| Tajriba                                         | Natija                                                     | Xulosa                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% paket yoʻqotish, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS 6% tezroq, baribir rsync dan 1.58 barobar tez    |
| 0% paket yoʻqotish, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Toza kanal tezroq, ammo quyidagi ikkita qatorga qarang            |
| 32 MSS + yoʻldagi qora tuynuk                            | PMTUD orqaga qaytish 0.26 s → taxminan 3 s                               | Kichik paket tasdiqlovchi ping qoʻshilgach, 0.26 s ga tiklandi     |
| 24 MSS dan yuqori + 128 KiB koʻp yoʻnalishli                 | hio toʻrt yoʻnalishli sinovi muvaffaqiyatsiz                                       | Kichik uzatishlar bitta yoʻnalishga tiqilib qoladi, 24 MSS dan yuqorisi qoʻllanilmaydi |
| 1% paket yoʻqotish, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS 7% tezroq                          |
| 5% paket yoʻqotish, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | 20 MSS da toʻsatdan paket yoʻqotish kuzatildi, 16 MSS eng barqaror      |
| 0% paket yoʻqotish, xuddi shu kanalda rsync                        | 2.31 s                                                   | 16 MSS 1.58 barobar tezroq                     |
| 1% paket yo‘qotish, bir xil kanal orqali rsync                        | 2.78 s                                                   | 16 MSS 1.82 baravar tez                     |
| 1% paket yo‘qotish, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Paket yo‘qotishda faqat `highspeed` ishlaydi           |
| 5% paket yo‘qotish, 1 / 2 / 4 port                      | 30 / 59 / 70 Mbps（4.26 / 2.14 / 1.82 s）                | 4 port eng yaxshi; 1 port rsync 3.64 s dan sekinroq |
| 1% paket yo‘qotish, 4 / 8 port                          | 1.55 s / 1.62 s                                          | 8 portda yaxshilanish yo‘q, 4 port saqlanadi             |
| 1% paket yo‘qotish, FEC 0 / 1 / 2 juftlik paketi                | 1.64 s / 3.50 s / 2.50 s；onlayn bayt 16.7 / 30.5 / 49.7 MB | FEC barqaror foyda bermaydi, aksincha oyna va ortiqcha ma’lumot sabab sekinlashadi    |

Shu asosda ikkita yordamchi o‘zgartirish joriy qilindi:

- `PmtudState` ketma-ket 3 ta katta paket yo‘qolgan va yaqinda kichik paket ACK bo‘lmagan holatda MTU’dan kichik Pingni faol yuboradi; Pong kelganda bu yo‘lni “kichik paketlar yetib boradi” deb belgilaydi va qora teshik tez ortga qaytishi uchun endi ilova qatlamidagi kichik paket trafigiga bog‘liq bo‘lmaydi. Tuzatishdan oldin 32 MSS `mixed_traffic_blackhole` ortga qaytishini 0.26 s dan taxminan 3 s gacha cho‘zgan, tuzatishdan keyin 0.26 s ga qaytgan, `general_loss` ham xato baholamaydi.
- `msync` sinxronizatsiya sessiyasi 16 MSS oladi, `mpath-core` kutubxonasi esa standart bo‘yicha IW10 ni saqlab qoladi, bu sinxron bo‘lmagan chaqiruvchilarga ta’sir qilmaslik uchun. 20 MSS 0% paket yo‘qotishda tezroq（1.41 s）, ammo 5% paket yo‘qotishda 1.97 s ga yomonlashadi; 24 MSS va undan yuqorisi 128 KiB uzatmani bitta yo‘lga tiqadi. 16 MSS 0/1/5% paket yo‘qotishda mos ravishda 6%/7%/8% tezroq, to‘rtta yo‘l esa baravar ishlatiladi.

FEC ham xuddi shunday ortga qaytadi: 1% paket yo‘qotishda 1/2 ta juftlik paketi onlayn baytlarni 1.8/3.0 baravarga oshiradi, tugash vaqti esa aksincha 1.64 s dan 3.50/2.50 s ga aylanadi; joriy kodda barqaror qo‘llanish oralig‘i yo‘q, shuning uchun noto‘g‘ri ishlatilmasligi uchun `--fec-parity` parametriga kiritilmaydi.

Yakuniy xulosa: `highspeed` + 4 port + 16 MSS hozirda eng barqaror kombinatsiya; kattaroq boshlang‘ich oyna faqat toza kanalda ustun, paket yo‘qotish yoki ko‘p yo‘lli kichik uzatmalarga duch kelganda yomonlashadi. Bu bosqichda benchmarklarning takrorlanish qobiliyati（bir marta joylashtirib butun matritsani ishga tushirish, kanal bo‘yicha nosozliklarni ajratish, ayrim natijalarni saqlash, rsync daemonini qayta urinish）va PMTUD kichik paket tasdig‘i joriy qilindi, FEC parametri kiritilmadi.

#### Haqiqiy kanallar A/B

Ochiq internet kanallarida bir xil 15.13 MiB siqilmaydigan fayl bilan 10 MSS va 16 MSS klientlarini navbatma-navbat ishga tushirib, har bir guruh 5 turdan iborat bo‘ldi, server tomonda bir xil versiya saqlanib, sinxronizatsiya mexanizmining `elapsed_ms` qiymati olindi:

| Kanal   | 10 MSS mediani | 16 MSS mediani | Juftlik geometrik o‘rtacha | G‘alabalar |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Ikki kanalning amalda o‘lchangan paket yo‘qotish darajasi mos ravishda 9–27% va 5–12% bo‘lib, simulyatsiyadagi 1% dan ancha yuqori, ammo 16 MSS baribir 4/5 turda tezroq, bu foyda faqat toza kanallarga xos emasligini ko‘rsatadi. Har bir guruhda bittadan tur ortga qaytgan, bu ochiq internet tebranishiga bog‘liq, uzluksiz tendensiya yo‘q.

#### n1→c1 yuklab olish yo‘nalishi A/B（2026-11）

Faqat `push`ni sinash yo‘nalish bo‘yicha og‘ish keltirib chiqarmasligi uchun `msync pull` va `rsync` daemon bilan bir xil ochiq internet hostlarida yuklab olish taqqoslamasi o‘tkazildi. Server n1 132 MiB ma’lumotga（128 MiB siqilmaydigan `rand.bin` + 1000 ta 4 KiB kichik fayl）ega, klient c1 har turda maqsad katalogni tozalab qayta yuklab oladi; msync 4 ta UDP portidan, rsync bitta TCP dan foydalanadi. Har bir guruh navbatma-navbat 3 turda ishga tushirilib, mediana olindi, vaqt hisobiga jarayon ishga tushishi va diskka yozish kiradi.

| Senariy                   | msync mediani | rsync mediani |  Tezlashtirish |           msync onlayn baytlari |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| To‘liq 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Faqat 1000 ta kichik fayl       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Nusxa mavjud, masofadagi tomon 1 MiB o‘zgartirildi |    1078 ms |    9860 ms | 9.15x | 1.86 MB（132.4 MB qayta ishlatildi） |

Uchta kuzatuv:

1. Katta faylni to‘liq yuklab olish barqaror ravishda taxminan 3 baravar bo‘ldi, uch tur mos ravishda 5129 / 4690 / 4846 ms, rsync esa 13325 / 14611 / 15105 ms, yakunni bitta turdagi anomaliya qiymat belgilamadi.
2. Kichik fayllardagi ustunlik kanal qurish va ommaviy indekslashdan keladi: rsync daemon har turda qaytadan sanab chiqadi va har bir fayl bo‘yicha kelishadi, msync esa bitta sessiya bilan butun katalog daraxtini yuklab oladi, 953 ms mahalliy katalogni aylanib chiqish va 1000 marta `rename` ning quyi chegarasiga yaqin.
3. 1 MiB qo‘shimcha faqat 1.86 MB onlayn bayt uzatdi, `reused_bytes=132414144`, bu CDC qayta ishlatishning ishlayotganini ko‘rsatadi; rsync ham faqat farqli bloklarni uzatsa-da, baribir 128 MiB uchun siljishli tekshiruvni bajarishi kerak, 9.5 s asosan mahalliy CPU da sarflandi. Birinchi tur 1574 ms keyingi ikki turdagi 1078 / 1048 ms dan yuqori, bu blok indeksini birinchi marta qayta qurish xarajati, barqaror holat uchun keyingi ikki turni ko‘rish kerak.

#### Takrorlash

```bash
# Ko‘p hostli yo‘naltirilgan matritsa（bir marta joylashtirish, nosoz kanallar o‘tkazib yuboriladi va qisman natijalar saqlanadi）
bun msync/bench/run_matrix.js

# Bir kompyuterda netns simulyatsiyasi: 100 ms RTT, 1% paket yo‘qotish, 4 ta port
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Bajarilmagan bandlar: c1→n1 uchun `s5_inc_mid`, shuningdek sea→n1 uchun `s2`–`s5` qarshi tomondagi SSH nozami sababli tugallanmadi; n1→sea uchun rsync 30 s nozami past chegara. Yuqoridagi yetishmovchiliklar "msync o‘lchanadigan barcha holatlarda rsync’dan sekinroq emas" xulosasiga ta’sir qilmaydi.
