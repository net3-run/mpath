### İnternetdə istiqamətli kanal

Birbaşa qoşula bilən ictimai hostlar arasında istiqamətli kanallar üzrə cüt-cüt sınaqlar aparılır: hər kanal ayrıca bir dəfə qurulur, sonra ardıcıl olaraq ən çoxu 5 ssenari işlədilir ki, “eyni maşının həm müştəri, həm də server kimi çıxış etməsi”ndən irəli gələn keş qərəzliyinin qarşısı alınsın. Ümumilikdə 11 kanal və 48 etibarlı ssenari var; qalan kombinasiyalar firewall, NAT və ya SSH zaman aşımı səbəbindən daxil edilməyib.

Test metodikası: 4 portlu UDP aqreqasiyası, `highspeed` tıxac nəzarəti, `--no-gitignore`; qarşı tərəf `msync serve --once`, müştəri isə `msync push`. `rsync` `-a` istifadə edir və `msync` ilə eyni yerləşdirilmiş korpus ağacından istifadə edir. Hər sınaq üçün maksimum zaman aşımı 30 s-dir; zaman aşımı “zaman aşımı qalibi” kimi qeyd olunur, dəyərlər uydurulmur.

#### Kanallara ümumi baxış

| Kanal | Ssenari sayı | msync cəmi | rsync cəmi | Ümumi sürətlənmə | Ssenari üzrə həndəsi orta |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea | 3 | 41.64s | zaman aşımı | zaman aşımı qalibi | - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Ssenarilər üzrə sürətlənmə nisbətləri

`s1_xz`: təxminən 16 MiB sıxıla bilməyən `.tar.xz`; `s2_tar`: təxminən 18 MiB sıxıla bilən `.tar`; `s3_small`: təxminən 2000 kiçik fayl; `s4_inc_tail` / `s5_inc_mid`: mövcud nüsxəyə 64 KiB quyruq / orta hissə artımı əlavə edir.

| Kanal | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1 | 1.82x | 2.03x | 2.21x | 1.98x | — |
| n1→sea | zaman aşımı | zaman aşımı | zaman aşımı | — | — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1 | 1.16x | — | — | — | — |

#### Məlumatlar nədən xəbər verir

1. Yüksək RTT və paket itkisi olan kanallar əsas döyüş meydanıdır. c1→sea, c2→n1, c3→n1 kimi qitələrarası kanallar stabil olaraq 2.5–4.7 dəfədir; n1→sea istiqamətində rsync-in üç ssenarisi də 30 s zaman aşımına düşür, msync isə hələ də 13–15 s ərzində tamamlanır. Bu onu göstərir ki, yüksək BDP ilə təsadüfi paket itkisinin eyni vaxtda təsiri altında tək TCP artıq işləmir, çoxportlu UDP aqreqasiyası + BBR üslublu bant genişliyi zondlaması isə hələ də irəliləyə bilir.
2. Aşağı RTT-li kanallarda qazanc daralır. local→sea-nın quyruq/orta artımları yalnız 1.10–1.45 dəfə, sea→n1-in sıxıla bilməyən tək faylı isə 1.16 dəfədir. RTT aşağı olduqda rsync-in boru xətti hələ RTT ilə bloklanmır; msync-in əl sıxışması, kanal qurması və blok-blok təsdiqləməsi sabit xərcə çevrilir; bu, ötürmə qabiliyyəti darboğazı deyil, kiçik tapşırıqların amortizasiyası məsələsidir.
3. Kiçik fayl ssenarisi xətt sürətindən deyil, kataloq indeksindən asılıdır. s3_small 9 ölçülə bilən kanalda 1.45–3.53 dəfədir və eyni kanallardakı böyük faylların əksəriyyətindən aşağıdır; 2000 faylın bloklara bölünməsi, xülasələri və hər faylın ayrıca diskə yazılması əhəmiyyətli pay tutur; optimallaşdırmanı davam etdirərkən portları artırmaq əvəzinə ilk növbədə indeks/diskə yazma boru xəttinə baxmaq lazımdır.
4. Artım ssenariləri hələ də “əvvəlcə xülasələri müqayisə et” məhdudiyyəti altındadır. Yalnız 64 KiB əlavə edildikdə belə, msync bütün indeksi skan etməlidir; 3–7 saniyəlik böyük fayl ötürmələrində amortizasiya edildikdən sonra hələ də 1.6–3.1 dəfədir, lakin mütləq vaxt artıq indeksin gəzdirilməsi ilə müəyyənləşir.

#### Darboğazlar və simulyasiya

Bir maşında iki şəbəkə ad fəzası arasında `tc netem` ilə 100 ms RTT və təsadüfi paket itkisi (hər istiqamətdə 1%) yeridilir; ictimai şəbəkə səs-küyü təcrid edildikdən sonra darboğaz təkrar yaradılır:

| Eksperiment | Nəticə | Qənaət |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% paket itkisi, 10 / 16 MSS | 1.55 s / 1.46 s | 16 MSS 6% daha sürətlidir və rsync-dən hələ də 1.58 dəfə sürətlidir |
| 0% paket itkisi, 20 / 32 MSS | 1.41 s / 1.34 s | Təmiz kanal daha sürətlidir, lakin aşağıdakı iki sətrə baxın |
| 32 MSS + yol qara dəliyi | PMTUD geri çəkilməsi 0.26 s → təxminən 3 s | Kiçik paketli təsdiq ping-i əlavə edildikdən sonra 0.26 s-ə bərpa olunur |
| 24 MSS-dən yuxarı + 128 KiB çoxyollu | hio dörd yollu sınaq uğursuz oldu | Kiçik ötürmələr bir yolda sıxışır, 24 MSS-dən yuxarı istifadə edilmir |
| 1% paket itkisi, 10 / 16 / 20 MSS | 1.64 / 1.53 / 1.50 s | 16 MSS 7% daha sürətlidir |
| 5% paket itkisi, 10 / 16 / 20 MSS | 1.82 / 1.68 / 1.97 s | 20 MSS-də qəfil paket itkiləri yaranır, 16 MSS ən sabitdir |
| 0% paket itkisi, eyni kanalda rsync | 2.31 s | 16 MSS 1.58 dəfə sürətlidir |
| 1% paket itki, eyni zəncirdə rsync                        | 2.78 s                                                   | 16 MSS 1.82 dəfə tez                     |
| 1% paket itki, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                     | Paket itkisi altında yalnız `highspeed` istifadə oluna bilər           |
| 5% paket itki, 1 / 2 / 4 port                      | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                | 4 port optimal; 1 port rsync 3.64 s-dən yavaş |
| 1% paket itki, 4 / 8 port                          | 1.55 s / 1.62 s                                          | 8 portda qazanç yoxdur, 4 port saxlanılır             |
| 1% paket itki, FEC 0 / 1 / 2 paritet paketi                | 1.64 s / 3.50 s / 2.50 s; xətt üzrə bayt 16.7 / 30.5 / 49.7 MB | FEC-də stabil qazanç yoxdur, əksinə pəncərə və artıqlıqla yavaşlayır    |

Buna əsasən iki əlavə dəyişiklik tətbiq edildi:

- `PmtudState` 3 ardıcıl böyük paket itkinin olduğu və son dövrdə kiçik paket ACK-nin olmadıqda, MTU-dan kiçik Ping aktiv göndərir; Pong alındıqda həmin yol "kiçik paketə çatıla bilər" kimi nişanlanır, bu da black hole sürətli geri çəkilməsinin tətbiq qatındakı kiçik paket axınına bağlı olmamasını təmin edir. Düzəlişdən əvvəl 32 MSS `mixed_traffic_blackhole` geri çəkilməsini 0.26 s-dən təqribən 3 s-ə uzadırdı, düzəlişdən sonra 0.26 s-ə qayıtdı, `general_loss` də yanlış müəyyən edilmir.
- `msync` sinxron sessiyası 16 MSS götürür, `mpath-core` kitabxanası hələ də IW10-dan istifadə edir, sinxron olmayan çağıranları təsirsiz qoymaq üçün. 20 MSS 0% paket itkisində daha tezdir (1.41 s), amma 5% paket itkisində 1.97 s-ə pisləşir; 24 MSS-dən yuxarı 128 KiB ötürməni tək bir yola sıxışdırır. 16 MSS 0/1/5% paket itkisində sırası ilə 6%/7%/8% tezdir və dörd yol hənəz bərabər istifadə olunur.

FEC də geri çəkilir: 1% paket itkisi altında 1/2 paritet paketi xətt üzrə baytları 1.8/3.0 dəfə artırır, tamamlanma müddəti əksinə 1.64 s-dən 3.50/2.50 s-ə keçir; mövcud kodda stabil tətbiq intervalı yoxdur, buna görə `--fec-parity` parametri daxil edilmir, yanlış istifadənin qarşısı alınır.

Nəticə: `highspeed` + 4 port + 16 MSS hazırda ən sabit kombinasiyadır; daha böyük ilkin pəncərə yalnız təmiz zəncirdə üstünlük təşkil edir, paket itkisinə və ya çoxyollu kiçik ötürməyə rast gəldikdə pisləşir. Bu mərhələdə əsasın təkrarolunan qabiliyyəti (bir dəfə yerləşdirilmə, tam matrisin icrası, zəncirlər üzrə uğursuzluq izolasiyası, qismən nəticələrin qorunması, rsync daemon yenidən cəhd) və PMTUD kiçik paket təsdiqi tətbiq edildi, FEC parametri daxil edilmədi.

#### Gerçək zəncir A/B

İctimai zəncirdə eyni 15.13 MiB sıxıla bilməyən faylla 10 MSS və 16 MSS istifadəçiləri növbə ilə işə salındı, hər qrupda 5 raund, server tərəfdə eyni versiya saxlanıldı, sinxron mühərimin `elapsed_ms` qiyməti alındı:

| Zəncir   | 10 MSS median | 16 MSS median | Cüt həndəsi orta | Qalib gəliş |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

İki linkin ölçülən paket itki faizləri müvafiq olaraq 9–27% və 5–12% təşkil edir, bu, simulyasiyadakı 1% dəyərindən xeyli yüksəkdir; lakin 16 MSS hələ də 4/5 raundda daha sürətlidir, bu da qazancın yalnız təmiz linklərə aid olmadığını göstərir. Hər qrupda bir raund geriləmə var; bu, ictimai şəbəkədə titrəmə ilə bağlıdır və ardıcıl tendensiya yoxdur.

#### n1→c1 çəkilmə istiqaməti A/B (2026-11)

Yalnız `push`-un ölçülməsi istiqamət sapması yarada bilməsi üçün, əlavə olaraq `msync pull` və `rsync` daemon eyni cüt ictimai ev sahiblərində çəkilmə müqayisəsi aparıldı. Server n1 132 MiB korpus saxlayır (128 MiB sıxıla bilməyən `rand.bin` + 1000 ədəd 4 KiB kiçik fayl), istifadəçi c1 hər raunda məqsəd qovluğunu təmizlədikdən sonra yenidən çəkir; msync 4 UDP portdan keçir, rsync tək TCP-dən. Hər qrup növbə ilə 3 raund işlədir, median götürülür, vaxtlama prosesin başladılması və diskə yazılmanı əhatə edir.

| Ssenari                   | msync median | rsync median |  Sürətlənmə |           msync xətt üzrə bayt |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Tam 132 MiB           |    4846 ms |   14611 ms | 3.02x |                 138.5 MB |
| Yalnız 1000 kiçik fayl       |     953 ms |    9381 ms | 9.84x |                   4.2 MB |
| Mövcud kopya, uzaqda 1 MiB dəyişiklik |    1078 ms |    9860 ms | 9.15x | 1.86 MB (132.4 MB yenidən istifadə) |

Üç müşahidə:

1. Böyük faylların tam çəkilməsi stabil 3 dəfə ətrafında qalır, üç raund uyğun gələn 5129 / 4690 / 4846 ms, rsync üçün 13325 / 14611 / 15105 ms, tək bir raundun anormal qiyməti nəticəni təyin etmir.
2. Kiçik fayllarda üstünlük zəncir qurulumu və toplu indeksdən gəlir: rsync daemon hər raunda yenidən siyahılayır və fayl üzrə müzakirə aparır, msync isə tək sessiya ilə bütün qovluq ağacını çəkir, 953 ms artıq yerli qovluq gəzməsi və 1000 `rename` çağırmasının sərhədinə yaxındır.
3. 1 MiB artımı yalnız 1.86 MB xətt üzrə bayt ötürür, `reused_bytes=132414144`, CDC yenidən istifadəsi işə düşdüyünü göstərir; rsync fərq bloklarını ötürsə də, 128 MiB üzərində süzülü yoxlamadan keçməli, 9.5 s əsasən yerli CPU-da keçir. İlk raund 1574 ms son iki raundun 1078 / 1048 ms-dən yüksəkdir, bu, ilk dəfə blok indeksinin bərpası xərccətidir, sabit rejim son iki raunda baxmalıdır.

#### Təkrarolunma

```bash
# Çox ev sahibi yönlü matris (bir dəfə yerləşdiril, uğursuz zəncirlər atlanır və qismən nəticələr saxlanılır)
bun msync/bench/run_matrix.js

# Tək maşın netns simulyasiyası: 100 ms RTT, 1% paket itkisi, 4 port
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Tamamlanmamış maddələr: c1→n1 üçün `s5_inc_mid` və sea→n1 üçün `s2`–`s5` qarşı tərəfin SSH zaman aşımı səbəbindən tam işləməyib; n1→sea üçün rsync 30 sn zaman aşımının alt həddidir. Yuxarıdakı çatışmazlıqlar "msync-in ölçülə bilən bütün ssenarilərdə rsync-dən gec olmadığı" nəticəsinə təsir etmir。
