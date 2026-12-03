# Cross-platform multi-path weak-network terminal

`bbb` — cross-platform weak-network interactive terminal va yakkali buyriq ijro qurili. U [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) yordamida SSH nazorat qatlami yo'lga qo'yishni tugatadi va uzoq sessiyalarni avtomatik ishga tushiradi, [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) orqali open internet IPv4 / IPv6, overlay tarmoq va LAN to'rt kanal UDP teshish hamda umumiy TCP agregatsiyasini bir vaqtda sinovdan o'tkazadi, [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) esa holat sinxronizatsiyasi, kursor uslubini o'tkazish va mahalliy tugma bashoratini ta'minlaydi.

Baricha sessiyalar bir xil fon rejimidagi daemon portlar havuzini bahamallik qiladi. Wi-Fi va hujayra tarmoq almashinuvida yoki vaqtincha tarmoq uzilgach, avtomatik ravishda qayta teshish o'tkaziladi va asl sessiya tiklanadi — uzoq terminaldan chiqish yoki `tmux`ni qayta yuklash talab qilinmaydi.

## Performans solishtirish

${ ./bench/overview.md }

## O'rnatish

Ikkala uchda bir vaqtda `bbb`ni ishga tushiring. Bu repodan yig'ilgach, `~/.config/action` sozlamasiga muvofiq tarqatish mumkin yoki to'g'ridan-to'g'ri mahalliy kompilyatsiya qilish:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Ishlatish

Interaktiv tizimga kirish va yakkali buyriq sintaksisi `ssh` bilan bir xil; TTY va uzoq buyriq uchraganda SSH konvensiyasiga muvofiq PTY avtomatik ajratiladi yoki o'tkazib yuboriladi.

```bash
# Uzoq terminalga interaktiv tizimga kirish
bbb user@host

# Uzoq yakkali buyriqni bajarish (PTY ajratilmaydi)
bbb user@host ls -la

# Uzoq interaktiv dasturga kirish uchun PTYni majburiy ajratish
bbb -t user@host tmux attach

# SSH orqali emas, ma'lum daemon porti va sessiya UUIDga to'g'ridan-to'g'ri ulanish
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Uzoq daemon jarayonini qayta ishga tushirish (uzoq bbb yangilangach bajariladi)
bbb --restart user@host

# Faqat lokal daemon jarayonini qayta ishga tushirish
bbb --restart

# Lokal bbb jarayon, ulanish va teshish holatini ko'rish
bbb --status

# Uzoq xost holatini ham ko'rish (SSH orqali bir marta snapshot olish)
bbb --status user@host

# Mashina o'qiladigan chiqish
bbb --status --json
```

Mijoz va uzoq `bbb` yo'lga qo'yish protokollari mos kelmasa, yo'lga qo'yish bosqichida versiya no mosligi to'g'ridan-to'g'ri xabar qilinadi, jim yo'qotishga tushmaydi. Ikkala uchdagi binary fayllar yangilangach, `bbb --restart user@host` orqali uzoq daemon yangi binaryga o'tkaziladi; qayta ishga tushirish shu daemon ustida ishlab turgan sessiyalarni tugatadi.

### Komanda qatori argumentlari

- `-t`, `--tty`: Uzoq buyriq ko'rsatilgan bo'lsa ham majburiy soxta terminal ajratish.
- `-T`, `--no-tty`: Soxta terminal ajratishni o'chiradi, `-t` bilan birga ishlatish mumkin emas。
- `-p`, `--port <PORT>`: Uzoq SSH portini qayta belgilash.
- `-i`, `--identity <PATH>`: SSH maxfiy kalit yo'lini ko'rsatish.
- `--ssh-host-key <POLICY>`: SSH xost kaliti siyosati, variantlar: `strict`, `accept-new` (standart), `no`.
- `--remote-bin <BIN>`: SSH orqali uzoqda ishga tushiriladigan `bbb` ijroiya fayli nomi, standart `bbb`.
- `--predict <MODE>`: Mahalliy echo bashorati, variantlar: `always` (standart), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Har bir manzil oilasi uchun parallel bog'langan UDP portlar soni, oraliq `1..=8`, standart `4`.
- `--tcp-only`: UDP teshishni o'chiradi, to'g'ridan-to'g'ri umumiy TCP kanalidan foydalanadi。
- `--timeout <SEC>`: Nol heartbeat va nol paket aloqasidan keyin uzoq sessiya PTYsini qaytarib olish uchun soniya, standart `86400`, `0` — qaytarib olinmaydi.
- `--daemon-idle <SEC>`: Sessiyalar soni nolga tushgandan keyin daemon chiqib ketish va socket olib tashlash uchun soniya, standart `60`, `0` — doimiy ishlaydi.
- `--sock <PATH>`: Lokal foydalanuvchi darajasidagi daemonning Unix socket yo'lini qayta belgilash.
- `--restart`: Foydalanuvchi darajasidagi daemonni qayta ishga tushirish; `[user@]host` bilan — SSH orqali shu xostda qayta tushirish, bo'lsa — lokalni qayta tushirish.
- `--direct <ADDR>`: SSH orqali emas, ishlayotgan daemon UDP/TCP endpointiga to'g'ridan-to'g'ri ulanish.
- `--uuid <HEX>`: `--direct` bilan birga ishlatiladigan 32 bitli on o'zbek sessiya kaliti.
- `--status`: Lokal daemon va sessiya holatini chiqarish; `[user@]host` bilan — uzoq holatni ham chiqarish.
- `--json`: `--status` yoki `--ls` natijalarini JSON formatda chiqarish.
- `--daemon`: Ochiq ravishda fon rejimida umumiy portlar daemon rejimida ishga tushirish.
- `--serve-session`: Standart kirish/chiqish orqali `MPCTL1` kadrlar yo'lga qo'yishini bajarish, yagona sessiyani foydalanuvchi darajasidagi daemonaga topshirish.
- `--ls`: Lokal foydalanuvchi darajasidagi daemonidagi jonli sessiyalarni ro'yxatga olish.
- `--attach <ID>`: Lokal jonli sessiya PTYsiga qayta ulanish va 0-kadr to'liq ekran sinxronizatsiyasini olib borish; TTYda `Ctrl-^ d` — uzoq sessiyani saqlab ajratish, `Ctrl-^ .` — uzish.
- `--kill <ID>`: Ko'rsatilgan 32 bitli on o'zbek sessiya ID ning jonli sessiyasini tugatish.

### Holatni ko'rish

`bbb --status` har bir jarayonning ishlash direktoriga yozilgan versiyalangan snapshotlarni o'qiydi, standart `<socket 目录>/bbb-stat/<pid>.stat`, har soniyada yangilanadi, jaroyon chiqib ketgandan yoki 30 soniya aloqasizlikdan so'ng tozalanadi. Shuning uchun：

- `--status` va daemon o'rtasida yangi IPC xabarlar yo'q, demak protokol versiyasi bog'lanish ham yo'q;
- daemon halokatli holatda yoki tarmoq tiklanishidan oldin ham holat o'qilishi mumkin;
- Snapshot hajmi doimiy chekka ega, yo'llar jadvali ko'pi bilan 32 qatordan iborat, yo'llar soni bilan chiziqli o'smaydi.

Chiqish uchta bo'limga ajratilgan: `daemon` — kuwaitilayotgan portlar, sessiyalar soni va bo'sh turishda chiqish siyosati; `client` — qaramqarshi tomonga, sessiya davomiyligi, bosqich, rtt/yo'qotish, jami yuborish/olish va yo'llar soni; `paths` — slot bo'yicha: lane turi, holat, rtt, yo'qotish, oynacha, yo'lda, jami yuborish/olish va mahalliy/qaramqarshi tomon manzillari. Terminalda holatga qarab ranglanadi, terminal emas yoki `--json` bo'lsa — oddiy matn yoki JSON chiqariladi.

### Zaif tarmoq tiklash

Tiklash standart holatda yoqilgan, sozlash talab qilinmaydi. Mijoz 600 ms jim bo'lsa, aloqa uzilgan deb belgilanadi va quyidagi tartibda tiklanadi:

1. So'nggi ma'lum nomzod manzillar orqali qayta teshish (UDP, 2.5 soniya byudjet);
2. Bir vaqtda qaramqarshi tomonga umumiy TCP portiga to'g'ridan-to'g'ri ulanish, birinchi muvaffaqiyatli bo'lgan g'olib;
3. Ikkalasi ham muvaffaqiyatsiz bo'lsa, SSH orqali qayta yo'lga qo'yish: uzoqda `--serve-session`ni ishga tushirish, ikkala tomonning eng so'nggi teshish profillarini almashdirish, server mijoz yangi manziliga qayta teshish olib boradi va yangi linkni bir xil mpath sessiyasiga issiq qo'shadi (uuid o'zgarmaydi, uzoq PTY va oqim holati saqlanadi).

Aloqa uzilganligini aniqlash asosi — mijoz tomon qabul qilingan xabarlar. Bo'sh sessiyalarni xato aniqlashdan saqlanish uchun, daemon bo'sh turishda har soniyada majburiy holat sinxronizatsiyasini (PTY) yoki 2 bayt heartbeat (exec) yuboradi va har bir mijoz heartbeatiga darhol javob beradi; faqat haqiqiy ikki tomonlama jimlikda tiklashga o'tiladi. 3-qadam SSH orqali oddiy chiquvchi TCPda nomzod manzillarni qayta muzokara qilishga tayanadi, server bir xil uuid uchun `CreateSession`ni idempotent qo'llaydi, faqat qayta teshadi, sessiyani qayta qurmaydi. Bir marta tiklash umumiy byudjeti 60 soniya, muvaffaqiyatsizlikdan so'ng 2/3/5/8/10 soniya backoff bilan qayta urinish.

Server tomon sessiya allaqachon mavjud bo'lmasa (masalan, uzoq `--timeout` muddati o'tganda yoki daemon qayta ishga tushirilganda), qayta yo'lga qo'yish yangi sessiya yaratadi, eski link `conv_id` mos kelmaydi, tiklash muvaffaqiyatsiz; bunda `bbb --restart user@host` orqali tozalashdan keyin qayta ulanish.

Diagnostika kalitlari (oddiy ishlatishda sozlamang): `BBB_ROAM_TEST_SEC=<soniya>` — sessiya shu soniyaga yetganda majburiy bir marta tiklashni o'tkazadi; `BBB_ROAM_TEST_SSH_ONLY=1` — birinchi ikki qadamni o'tkazib yuboradi, faqat SSH orqali qayta yo'lga qo'yish.

### Daemon va xavfsizlik

- Socket direktoriyasi normalizatsiyadan so'ng egalik va `0700` ruxsatnomalari tekshiriladi, socket o'zi `0600`.
- Birinchi paketdan oldin `SO_PEERCRED` (Linux) / `getpeereid` (macOS) orqali boshqa UIDga ega mijozlarni to'sib qo'yish.
- Daemon faqat komanda qatori `--sock` o'z yo'li bilan aniq mos tushgan va qaramqarshi tomon chiqib ketgan yoki javob bermayotgan eski socketlarni olib qoladi.
- Linuxda `pidfd_open` + `pidfd_send_signal` ishlatiladi, qolgan Unixda fon rejimida identifikatsiya qayta tasdiqlanadi, PID qayta foydalanishdan kelib chiqadigan TOCTOU olib tashlanadi.
- PTY kirish, exec stdin (Unix) va daemon chiqish navbati uchun 4 MiB backpressure cheklovi qo'yilgan, bloklanish yoki butun tizimni qulashi oldini olish uchun.

## Performans baholash tafsilotlari

${ ./bench/detail.md }
