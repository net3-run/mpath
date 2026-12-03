# Çapraz platform çok yollu zayıf ağ terminali

`bbb`, çapraz platform zayıf ağ etkileşimli terminali ve tek satır komut çalıştırma aracıdır. [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) ile SSH kontrol düzlemi yönlendirmesini tamamlayıp uzak oturumu otomatik olarak başlatır; [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) aracılığıyla genel ağ IPv4 / IPv6, kapsama ağı ve LAN olmak üzere dört kanallı UDP delme ile paylaşılmış TCP toplulaştırması aynı anda denenir; [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) durum senkronizasyonu, imleç stilleri aktarımı ve yerel tuş tahmini sağlar.

Tüm oturumlar aynı arka plan daemon port havuzunu paylaşır. Wi-Fi ile hücresel ağ arasında geçiş yapıldığında veya geçici ağ kesintisi olduğunda delme işlemi otomatik olarak yeniden yapılır ve orijinal oturum geri yüklenir; uzak terminalden çıkma veya `tmux`'u yeniden yükleme gerekmez.

## Performans Karşılaştırması

${ ./bench/overview.md }

## Kurulum

İki uçta da aynı anda `bbb` çalıştırın. Bu depoda derlemeden sonra `~/.config/action` yapılandırmasına göre dağıtım yapabilirsiniz veya doğrudan yerel olarak derleyebilirsiniz:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Kullanım

Etkileşimli oturum açma ve tek satır komutların sözdizimi `ssh` ile aynıdır; TTY ve uzak komutla karşılaşıldığında PTY, SSH sözleşmeleri gereğince otomatik olarak atanır veya atlanır.

```bash
# Uzak terminalde etkileşimli oturum açma
bbb user@host

# Uzak tek satır komut çalıştırma (PTY atanmaz)
bbb user@host ls -la

# Uzak etkileşimli programa girmek için PTY'yi zorunlu atama
bbb -t user@host tmux attach

# SSH olmadan bilinen daemon portu ve oturum UUID'sine doğrudan bağlantı
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Uzak daemonu yeniden başlatma (uzak bbb güncellendikten sonra çalıştırın)
bbb --restart user@host

# Yalnızca yerel daemonu yeniden başlatma
bbb --restart

# Yerel bbb süreci, bağlantı ve delme durumunu görüntüleme
bbb --status

# Uzak ana bilgisayar durumunu aynı anda görüntüleme (SSH üzerinden anlık görüntü alınır)
bbb --status user@host

# Makine okunabilir çıktı
bbb --status --json
```

İstemci ile uzak `bbb` arasındaki yönlendirme protokolü tutarsız olduğunda, yönlendirme aşamasında doğrudan sürüm uyumsuzluğu bildirilir; sessizce düşürme yapılmaz. İki uçtaki ikili dosyaları güncelledikten sonra, uzak daemonun yeni ikiliye geçmesi için `bbb --restart user@host` kullanın; yeniden başlatma, bu daemon üzerinde çalışan oturumları sonlandırır.

### Komut Satırı Parametreleri

- `-t`, `--tty`: Uzak komut belirtilmiş olsa bile sözde terminali zorunlu atar.
- `-T`, `--no-tty`: Sözde terminal atamasını devre dışı bırakır; `-t` ile birlikte kullanılamaz.
- `-p`, `--port <PORT>`: Uzak SSH portunu geçersiz kılar.
- `-i`, `--identity <PATH>`: SSH özel anahtar yolunu belirtir.
- `--ssh-host-key <POLICY>`: SSH ana bilgisayar anahtarı politikası; seçenekler: `strict`, `accept-new` (varsayılan), `no`.
- `--remote-bin <BIN>`: SSH üzerinden uzaktan başlatılan `bbb` çalıştırılabilir dosyası adı; varsayılan `bbb`.
- `--predict <MODE>`: Yerel yankı tahmini; seçenekler: `always` (varsayılan), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Her adres ailesi için eşzamanlı bağlanan UDP portu sayısı; aralık `1..=8`, varsayılan `4`.
- `--tcp-only`: UDP delmeyi devre dışı bırakır, paylaşılmış TCP kanalını doğrudan kullanır.
- `--timeout <SEC>`: Sıfır kalp atışı ve sıfır veri paketi sonrası uzak oturum PTY'sini geri almak için saniye; varsayılan `86400`, `0` geri alma yapılmaz.
- `--daemon-idle <SEC>`: Oturum sayısı sıfıra düştükten sonra daemonun çıkıp soketi kaldırmadan önce geçen saniye; varsayılan `60`, `0` kalıcıdır.
- `--sock <PATH>`: Yerel kullanıcı düzeyi daemon Unix soketi yolunu geçersiz kılar.
- `--restart`: Kullanıcı düzeyi daemonu yeniden başlatır; `[user@]host` ile belirtildiğinde SSH üzerinden ilgili ana bilgisayarı, belirtilmediğinde yerel daemonu yeniden başlatır.
- `--direct <ADDR>`: SSH kullanmadan, çalışmakta olan daemonun UDP/TCP ucuna doğrudan bağlantı kurar.
- `--uuid <HEX>`: `--direct` ile birlikte kullanılan 32 bitlik onaltılı oturum anahtarı.
- `--status`: Yerel daemon ve oturum durumunu çıktılar; `[user@]host` ile belirtildiğinde uzak durumu da çıktılar.
- `--json`: `--status` veya `--ls` sonuçlarını JSON olarak çıktılar.
- `--daemon`: Arka plan paylaşılmış port daemon modunda açıkça başlatır.
- `--serve-session`: Standart giriş/çıktı üzerinden `MPCTL1` kare yönlendirmesini gerçekleştirir; tekli oturumu kullanıcı düzeyi daemonic devrederek emanet eder.
- `--ls`: Yerel kullanıcı düzeyi daemondaki canlı oturumları listeler.
- `--attach <ID>`: Yerel canlı oturumun PTY'sine yeniden bağlanır ve 0. kareden tam ekran senkronizasyon yapar; TTY'de `Ctrl-^ d` uzak oturumu koruyup ayrılır, `Ctrl-^ .` bağlantıyı keser.
- `--kill <ID>`: Belirtilen 32 bitlik onaltılı oturum ID'sine sahip canlı oturumu sonlandırır.

### Durum İzleme

`bbb --status`, her sürecin çalışma dizinine yazdığı sürümle işaretlenmiş anlık görüntüyü okur; varsayılan yol `<socket 目录>/bbb-stat/<pid>.stat`, her saniye yenilenir, süreç çıkıp 30 saniye boyunca erişilemez hale geldikten sonra temizlenir. Dolayısıyla:

- `--status`, daemon ile arasında yeni IPC mesajı taşımaz; dolayısıyla protokol sürüm bağlanması da yoktur.
- Daemon donmuş veya ağ geri kazanımından önce bile durum okunabilir.
- Anlık görüntü boyutu sabit bir üst sınıra sahiptir; yol tablosu en fazla 32 kayıt içerir ve yol sayısı arttıkça doğrusal olarak şişmez.

Çıktı üç bölümden oluşur: `daemon`, dinlenen portları, oturum sayısını ve boşta çıkış politikasını listeler; `client`, karşı tarafı, oturum süresini, aşamayı, rtt/kayıp oranını, kümülatif alım/gönderim ve yol sayısını listeler; `paths`, her slot için şerit türü, durum, rtt, kayıp, pencere, yola çıkan, kümülatif alım/gönderim ve yerel/karşı adresi listeler. Terminalde duruma göre renklendirme yapılır; terminal dışı ortamda veya `--json` ile düz metin ya da JSON çıktısı verilir.

### Zayıf Ağ Geri Kazanımı

Geri kazanım varsayılan olarak etkin; yapılandırma gerekmez. İstemci, 600 ms sessizlik sonrası bağlantı kaybı olarak değerlendirilir ve aşağıdaki sırayla geri kazanılır:

1. En son bilinen aday adresle yeniden delme (UDP, 2,5 saniye bütçe);
2. Aynı anda karşı tarafın paylaşılmış TCP portuna doğrudan bağlantı; önce başarılı olan kazanır.
3. İkisi de başarısız olursa SSH üzerinden yeniden yönlendirme: uzak `--serve-session` başlatılır, tarafların en son delme profilleri değiş tokuş edilir, sunucu istemcinin yeni adresine yeniden delme yapar ve yeni bağlantıyı aynı mpath oturumuna sıcak ekler (uuid değişmez, uzak PTY ve akış durumu korunur).

Bağlantı kaybı tespiti, istemcinin aldığı paketlere dayanır. Boşta oturumların yanlışlıkla tespit edilmesini önlemek için daemon, boşta iken her saniye durum senkronizasyonu (PTY) veya 2 baytlık kalp atışı (exec) zorunlu olarak gönderir ve istemcinin her kalp atışına anında yanıt verir; yalnızca gerçek çift yönlü sessizlik geri kazanımı tetikler. 3. adım, SSH üzerinden sıradan çıkış TCP'siyle aday adreslerin yeniden müzakere edilmesine dayanır; sunucu, aynı uuid için `CreateSession` çağrısına idempotent yanıt verir, yalnızca yeniden delme yapılır, oturum yeniden inşa edilmez. Tek seferlik geri kazanım için toplam bütçe 60 saniyedir; başarısızlık durumunda 2/3/5/8/10 saniyelik geri çekilme ile yeniden deneme yapılır.

Sunucu oturumu artık mevcut değilse (ör. uzak `--timeout` süresi doldu veya daemon yeniden başlatıldı), yeniden yönlendirme yeni bir oturum oluşturur; eski bağlantının `conv_id`'si artık eşleşmez, geri kazanım başarısız olur; bu durumda `bbb --restart user@host` ile temizleyip yeniden bağlanın.

Tanılama anahtarları (normal kullanımda ayarlamayın): `BBB_ROAM_TEST_SEC=<sn>` oturumun belirtilen saniyesinde geri kazanımı zorlar; `BBB_ROAM_TEST_SSH_ONLY=1` ilk iki adımı atlar ve yalnızca SSH yeniden yönlendirmesini yürütür.

### Daemon ve Güvenlik

- Soket dizini normalleştirdikten sonra sahip ve `0700` izinleri doğrulanır; soket kendisi `0600` izinlerle oluşturulur.
- İlk paket öncesinde `SO_PEERCRED` (Linux) / `getpeereid` (macOS) ile dış UID istemcileri engellenir.
- Daemon, yalnızca komut satırı `--sock` ve kendi yoluyla tam eşleşen ve karşı tarafın zaten çıkmış veya yanıt vermez durumda olduğu eski soketleri devralır.
- Linux'ta `pidfd_open` + `pidfd_send_signal` kullanılır; diğer Unix sistemlerde kimlik arka planda yeniden doğrulanır, bu da PID yeniden kullanımından kaynaklanan TOCTOU'yu ortadan kaldırır.
- PTY girişi, exec stdin'i (Unix) ve daemon çıktı kuyrukları, tıkanmayı veya tüm makineyi yavaşlatmayı önlemek için 4 MiB geri basıncı üst sınırıyla sınırlıdır.

## Performans Değerlendirme Detayı

${ ./bench/detail.md }
