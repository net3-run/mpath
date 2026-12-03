# Krosplatforma, çoxlu kanal zəif şəbəkə terminalı

`bbb` krosplatforma zəif şəbəkə interaktiv terminalı və tək sətirli komuta icra alətidir. O, [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) vasitəsilə SSH idarəetmə sahəsi başlanğıcını tamamlayır və uzaq sessiyaları avtomatik başlatır, [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) vasitəsilə eyni vaxtda ictimai IPv4 / IPv6, üst-üstə şəbəkə və LAN dörd kanalında UDP deşik açma və paylaşılacaq TCP ağregasiyasını həyata keçirir, [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) isə vəziyyət sinxronizasiyası, kursor stili keçirmə və lokal klaviş proqnozunu təmin edir.

Bütün sessiyalar eyni fon daemon port havuzunu paylaşır. Wi-Fi və hüceyrəli şəbəkə arasında keçid və ya müvəqqəti şəbəkə kəsintisindən sonra avtomatik olaraq yenidən deşik açılır və əvvəlki sessiya bərpa olunur; uzaq terminaldan çıxmaq və `tmux`-ı yenidən yükləmək tələb olunmur.

## Performans müqayisəsi

${ ./bench/overview.md }

## Quraşdırma

Hər iki tərəfdə eyni vaxtda `bbb` icra olunur. Bu repozitoriyada qurduqdan sonra `~/.config/action` konfiqurasiyası vasitəsilə paylanı bilər və ya birbaşa lokal kompilasiya edilə bilər:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## İstifadə

İnteraktiv giriş və tək sətirli komuta sintaksisi `ssh` ilə eynidir; TTY və uzaq komutalar qarşılaşdıqda PTY SSH konvensiyasına əsasən avtomatik təyin olunur və ya ötürülür.

```bash
# Uzaq interaktiv terminala giriş
bbb user@host

# Uzaq tək sətirli komuta icrası (PTY təyin olunmur)
bbb user@host ls -la

# Zorla PTY təyin edərək uzaq interaktiv proqrama keçid
bbb -t user@host tmux attach

# SSH-dən kənarı, məlum daemon portu və sessiya UUID-nə birbaşa bağlantı
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Uzaq daemonu yenidən başlat (uzaqda bbb yeniləndikdən sonra icra olunur)
bbb --restart user@host

# Yalnız bu cihazdakı daemonu yenidən başlat
bbb --restart

# Bu cihazdakı bbb proseslərini, bağlantıları və deşik açma vəziyyətini yoxla
bbb --status

# Eyni vaxtda uzaq hostun vəziyyətini yoxla (SSH vasitəsilə bir dəfə snapşot götürülür)
bbb --status user@host

# Maşın oxuna bilən output
bbb --status --json
```

Məşət və uzaq `bbb` başlanğıc protokolu uyğun gəlmədikdə, başlanğıc mərhələsində birbaşa versiya uyğunluğu xətası göstərilir; sükut rejimində endirilmə baş verməz. Hər iki binary yeniləndikdən sonra, uzaq daemonun yeni binary ilə işləməsi üçün `bbb --restart user@host` istifadə edin; yenidən başlatma bu daemon üzərində icra olunan sessiyaları dayandıracaq.

### Komut sətiri parametrləri

- `-t`, `--tty`: Uzaq komuta göstərilsə belə, pseudo-terminal təyinini məcburi etmək.
- `-T`, `--no-tty`: Pseudo-terminal təyinini qadağa; `-t` ilə birlikdə istifadə oluna bilməz.
- `-p`, `--port <PORT>`: Uzaq SSH portunu əvəz etmək.
- `-i`, `--identity <PATH>`: SSH gizli açar yolunu təyin etmək.
- `--ssh-host-key <POLICY>`: SSH host açar siyasəti; seçimlər: `strict`, `accept-new` (standart), `no`.
- `--remote-bin <BIN>`: Uzaqda SSH vasitəsilə başlanan `bbb` icra olunan fayl adı; standart `bbb`.
- `--predict <MODE>`: Lokal echo proqnozu; seçimlər: `always` (standart), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Hər ünvan ailəsi üçün eyni vaxtda bağlanan UDP port sayı; aralıq `1..=8`, standart `4`.
- `--tcp-only`: UDP deşik açmanı qadağa; birbaşa paylaşılacaq TCP kanalından istifadə.
- `--timeout <SEC>`: Sıfır heartbeat və sıfır məlumat paketi əlaqəsindən sonra uzaq sessiya PTY-nin geri qaytarılması üçün saniyə; standart `86400`, `0` geri qaytarılmayacaq.
- `--daemon-idle <SEC>`: Sessiya sayı sıfıra düşdükdən sonra daemonun çıxması və soketin silinməsi üçün saniyə; standart `60`, `0` davamlı.
- `--sock <PATH>`: Lokal istifadəçi səviyyəli daemonun Unix soket yolunu əvəz etmək.
- `--restart`: İstifadəçi səviyyəli daemonu yenidən başlat; `[user@]host` olduqda SSH vasitəsilə həmin hostda yenidən başlat, olmadığıda lokal yenidən başlat.
- `--direct <ADDR>`: SSH-dən kənarı, işləyən daemonun UDP/TCP nöqtəsinə birbaşa bağlantı.
- `--uuid <HEX>`: `--direct` ilə birlikdə istifadə olunan 32-bitlik onaltılı sessiya açarı.
- `--status`: Lokal daemon və sessiya vəziyyətini çıxarmaq; `[user@]host` olduqda uzaq vəziyyəti də göstərmək.
- `--json`: `--status` və ya `--ls` nəticələrini JSON formatında çıxarmaq.
- `--daemon`: Açığı fon paylaşılacaq port daemon rejimində başlatmaq.
- `--serve-session`: Standart giriş/çıxış vasitəsilə `MPCTL1` çərçivə başlanğıcını icra etmək; tək sessiyanı istifadəçi səviyyəli daemonə həvalə etmək.
- `--ls`: Lokal istifadəçi səviyyəli daemon-da fəaliyyət göstərən sessiyaları siyahılaşdırmaq.
- `--attach <ID>`: Lokal fəaliyyət göstərən sessiyanın PTY-nə yenidən qoşulmaq və 0 çərçivəsindən tam ekran sinxronizasiyası; TTY-də `Ctrl-^ d` uzaq sessiyanı saxlayıb ayırmaq, `Ctrl-^ .` bağlantını kəsmək.
- `--kill <ID>`: Mövcud 32-bitlik onaltılı sessiya ID-si ilə fəaliyyət göstərən sessiyanı dayandırmaq.

### Vəziyyət baxışı

`bbb --status` hər prosesin işləmə qovuzuna yazdığı versiyal snapşotları oxuyur; standart `<socket 目录>/bbb-stat/<pid>.stat`, hər saniyə yenilənir, proses çıxışından və ya əlaqənin itirilməsindən 30 saniyə sonra təmizlənir. Buna görə:

- `--status` və daemon arasında yeni IPC mesajı yoxdur, deməli protokol versiya rabitəsi də mövcud deyil;
- Daemonun saxta ölümündən və ya şəbəkə bərpasından əvvəl də vəziyyət oxuna bilər;
- Snapşot həcmi sabit üst limitə malikdir; yol cədvəli maksimum 32 qeydə malikdir, yol sayı ilə xətti olaraq böyümür.

Output üç hissəyə bölünür: `daemon` dinləyən portları, sessiya sayını və boşda çıxış siyasətini siyahılaşdırır; `client` rəqibi, sessiya müddətini, mərhələni, rtt/paket itgisini, ümumi ötürmə/qəbzi və yol sayını siyahılaşdırır; `paths` slot üzrə lane növünü, vəziyyəti, rtt-i, itkini, pəncərəni, getirməni, ümumi ötürmə/qəbzi və lokal/rəqib ünvanlarını siyahılaşdırır. Terminalda vəziyyətə görə rəngləmə, qeyri-terminal və ya `--json` zamanı düz mətn və ya JSON çıxarılır.

### Zəif şəbəkə bərpası

Bərpə standart olaraq aktivdir, konfiqurasiya tələb olunmur. Məşətin 600 ms sükutu əlaqənin itirilməsi kimi təsdiqlənir; aşağıdakı ardıcıllıqla bərpa olunur:

1. Sonuncu məlum namizəd ünvan ilə yenidən deşik açmaq (UDP, 2.5 saniyə büdcə);
2. Eyni vaxtda rəqibin paylaşılacaq TCP portuna birbaşa bağlantı; ilk uğur qazanan qalib gəlir;
3. İkisi də uğursuz olduqda SSH vasitəsilə yenidən başlatmaq: uzaq `--serve-session` başlatmaq, hər iki tərəfin son deşik açma profilini mübadilə etmək, server tərəfin məşətin yeni ünvanına yenidən deşik açmaq və yeni bağlantını eyni mpath sessiyasına isti qoşulma (uuid dəyişmir, uzaq PTY və axın vəziyyəti qorunur).

Əlaqənin itirilməsi müəyyən edilməsi məşətin qəbzlədiyi paketlərə əsaslanır. Boş sessiyaların yanlış qiymətləndirilməsinin qarşısını almaq üçün daemon boş vaxtlarda hər saniyə məcburi olaraq vəziyyət sinxronizasiyası (PTY) və ya 2 baytlıq heartbeat (exec) göndərir və məşətin hər heartbeatinə dərhal cavab verir; yalnız həqiqi ikifətli sükut bərpanı təşəbbüs edir. 3-cü addım bu adi xarici TCP-ni namizəd ünvanların yenidən danışıqda qorunması üçün istifadə edir; server eyni uuid üçün `CreateSession` idempotentdir — yalnız yenidən deşik açır, sessiyanı yenidən qurmur. Tək bərpə ümumi büdcəsi 60 saniyə; uğursuzluqdan sonra 2/3/5/8/10 saniyə geri çəkilmə ilə təkrar cəhd.

Server sessiyası artıq mövcud olmadıqda (məsələn, uzaq `--timeout` müddəti bitmiş və ya daemon yenidən başlanmış), yenidən başlanğıc yeni sessiya yaradacaq; köhnə bağlantının `conv_id`-i artıq uyğun gəlməyəcək, bərpa uğursuz olacaq. Bu halda `bbb --restart user@host` ilə təmizləyib yenidən qoşulma.

Diaqnoz açğları (adi istifadə zamanı təyin etməyin): `BBB_ROAM_TEST_SEC=<saniyə>` sessiyanın həmin saniyəsində məcburi bir bərpa icra edir; `BBB_ROAM_TEST_SSH_ONLY=1` ilk iki addımı atlayır, yalnız SSH yenidən başlanğıcından istifadə edir.

### Daemon və təhlükəsizlik

- Soket qovuzunun normallaşdırmasından sonra sahib və `0700` icrazaları yoxlanılır; soket özə `0600` icrazasına malikdir.
- İlk pakettən əvvəl `SO_PEERCRED` (Linux) / `getpeereid` (macOS) vasitəsilə xarici UID məşətləri kəs.
- Daemon yalnız komut sətiri `--sock` və öz yolunun dəqiq uyğunluq, rəqibin çıxmış və ya cavab verməyən köhnə soketləri qəbul edir.
- Linux `pidfd_open` + `pidfd_send_signal` istifadə edir; digər Unix sistemləri fonda kimliyi yenidən yoxlayır, beləliklə PID təkrar istifadəsindən qaynaqlanan TOCTOU aradan qaldırılır.
- PTY girişi, exec stdin (Unix) və daemon çıxış növbəsi üçün hamısı 4 MiB geri təzyiq limiti qoyulur; bloklanma və ya bütün maşının çöküntülənməsinin qarşısı alınır.

## Performans qiymətləndirmə detalları

${ ./bench/detail.md }
