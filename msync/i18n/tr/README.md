# Çok yollu artımlı dosya senkronizasyonu

`msync`, yüksek gecikme, rastgele paket kaybı ve ağlar arası dizin dağıtımı senaryolarına yönelik artımlı senkronizasyon sağlayan bir komut satırı aracıdır; ayrıca gömülü kütüphane olarak da kullanılabilir.

[mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) üzerinden kontrol kanalı kurar ve uzak tarafta alıcıyı otomatik olarak başlatır; çift yığınlı genel ağ ve kapsama ağı üzerinden dört kanallı eşzamanlı delme aktarımı gerçekleştirir. Delme başarısız olduğunda [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) çok yollu TCP birleştirmesine geri döner ve DPLPMTUD ile yol MTU'sunu uyarlanarak keşfeder.

Veri katmanında FastCDC içerik parçalama, aralık özet karşılaştırması, sıfır RTT artımlı doğrudan itme ve sıfır kopyalamalı `Bytes` çerçeve akışı kullanılır; gerçek hat hızına göre uyarlanarak `zstd` şeffaf aktarımı yapılır. Dizin dizini düzleştirilmiş sıralı tablo ve önek özetlerinden oluşur; büyük dosya parçalama, BLAKE3 kök karma değeri ve parça özetlerinin tümü tek bir disk okuma turunda tamamlanır.

## Performans karşılaştırması

${ ./bench/overview.md }

## Kurulum

İstemci ve uzak alıcının her ikisine de `msync` kurulu olmalıdır. Uzak tarafta kurulu değilse komut satırı `127` çıkış kodu ve kurulum talimatı döndürür:

```bash
cargo install msync
```

Yalnızca asenkron artımlı senkronizasyon kütüphanesi olarak entegre edilecekse `Cargo.toml` içinde varsayılan `cli` özelliği devre dışı bırakılabilir (`default-features = false`).

## Kullanım

Konum parametreleri sözdizimi yaygın dizin senkronizasyon araçlarıyla aynıdır. İlk kez SSH üzerinden kontrol kanalı kurulduktan sonra delme ve eşzamanlı aktarım otomatik olarak tamamlanır:

```bash
# Yerel dizini uzak tarafa gönderme
msync -avz ./src user@host:/srv/assets

# Artımlı planı önizleme, günlük ve geçici dosyaları hariç tutma
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Uzak taraftan yerel dizine çekme
msync -avz user@host:/srv/assets ./dst
```

Doğrudan bağlantı modu uzak tarafta çoklu UDP portlarını dinler; istemcinin yalnızca bir giriş adresi yeterlidir, el sıkışma aşamasında otomatik olarak tüm portlara genişletilir:

```bash
# Uzak taraf dinlemesi; :0 portu sistem tarafından atanır ve oturumlar arası sabit tutulur
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Gönderme, çekme veya çift yönlü senkronizasyon
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Yerel NAT türü ve çift yığın/kapsama ağı aday adreslerini tespit etme
msync probe
msync probe --json
```

### Gömülü kütüphane

```rust
//! Tek iş parçacıklı `hio` çalışma zamanında `StandaloneSecretAuth`, `bind_listener`, `serve_conn` ve `run_pull` kullanarak yerel döngüsel çekme senkronizasyonu yapma örneği.

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## Güvenlik

Doğrudan UDP/TCP modları için paylaşılan bir anahtar (`--secret` veya `--secret-file`) sağlanmalıdır; sağlanmadığında doğrudan hata bildirilip çıkış yapılır, yerleşik varsayılan değere geri dönülmez. Yalnızca yerel testler için `--insecure-dev-secret` kullanılabilir. Kütüphane çağrısında `SyncConfig::session_key` ayarlanmazsa uyarı verilir ve herkese açık geliştirme anahtarı kullanılır; üretim ortamlarında açıkça iletilmelidir.

Veri katmanı, oturum anahtarından türetilen yönlendirilmiş AES-256-GCM şifrelemesi kullanır; paket bazında doğrulama ve tekrar oynatma koruması sağlar. Değiştirilmiş veya sahte kontrol çerçeveleri şifre çözme aşamasında reddedilir. Anahtarlar `Debug` çıktısında maskelenir ve serbest bırakıldığında sıfırlanır.

Diska yazma yolu çözümü, senkronizasyon kök dizininin dosya tanımlayıcısını referans noktası olarak alır: Linux öncelikli olarak `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` kullanır; diğer Unix sistemlerinde `O_NOFOLLOW` ile kademeli doğrulama yapılır, sembolik bağlantı kaçışları engellenir. Doğrulama ile ardından yola göre açma arasında eşzamanlı değiştirme penceresi hâlâ mevcuttur; TOCTOU'yu tamamen ortadan kaldırmak için diska okuma/yazma işlemlerinin tamamen fd göreceli işlemlere dönüştürülmesi gerekir, bu bir sonraki iyileştirme hedefidir.

## Durum önbelleği

Senkronizasyon kök dizinindeki `.msync/` klasörü, parça dizinini ve senkronizasyon temel çizgisini saklayarak değiştirilmemiş dosyaların atlanmasını sağlar. Durum dosyaları 16 baytlık bir doğrulama son eki taşır; yazıldıktan sonra diska senkronize edilir ve üst dizin yenilenir. Güç kesintisi veya kesintiye uğramış önbellekler yüklenirken atılır ve ilk senkronizasyona göre yeniden oluşturulur.

Aynı dizinde aynı anda yalnızca bir yazma oturumuna izin verilir: `.msync/state.lock` dosyası `File::try_lock` ile ele geçirilir, ikinci yazma işlemi doğrudan hata verir. Prova modu bu dizini oluşturmaz.

## Parametreler

### Genel parametreler

- `-a`, `--archive`: Arşiv senkronizasyonu ön ayarı, uyumluluk işareti, dizin özyinelemesini etkinleştirir.
- `-r`, `--recursive`: Dizini özyinelemeli olarak tarar (varsayılan olarak etkindir).
- `-z`: `zstd` aktarım sıkıştırması ön ayarını etkinleştirir.
- `-v`, `--verbose`: Aktarım istatistik ayrıntılarını görüntüler.
- `-q`, `--quiet`: Hata dışı çıktıları bastırır.
- `-P`, `--progress`: Aktarım ilerleme telemetrisini görüntüler.
- `-n`, `--dry-run`: Senkronizasyon planını prova eder, disk dosyalarını yazmaz veya silmez.
- `--stall-timeout <SECS>`: Belirtilen saniye boyunca artımlı bayt gelmezse veya diska yazma yapılmazsa işlemi durdurur (varsayılan `60`, `0` devre dışı bırakır).
- `--exclude <PATTERN>`: Jeneratör desenine göre yolları hariç tutar, birden çok kez belirtilebilir.
- `--subdir <PATH>`: Senkronizasyon kapsamını göreceli bir alt dizinle sınırlar.
- `--no-gitignore`: `.gitignore` dosyasını okumaz.
- `--ignore-file <PATH>`: Özel göz ardı etme kuralları dosyasını belirtir.
- `--delete`: Karşı tarafa silme işlemlerini senkronize eder.
- `--conflict <POLICY>`: Çakışma çözüm politikası; seçenekler `newest` (varsayılan) veya `keep-both`.
- `--watch`: Dosya sistemi değişikliklerini sürekli izler ve artımlı senkronizasyon yapar.

### Aktarım ve bağlantı

- `-p`, `--ssh-port <PORT>`: SSH bağlantı portunu geçersiz kılar.
- `-i`, `--identity <KEY_PATH>`: SSH özel anahtarını belirtir, birden çok kez belirtilebilir.
- `--remote-bin <BIN>`: Uzak tarafta çalıştırılacak `msync` yolu, varsayılan `msync`.
- `--strict-host-key <POLICY>`: SSH ana makine anahtarı politikası; seçenekler `accept-new` (varsayılan), `strict` veya `insecure`.
- `--tcp-only`: UDP delme işlemini atlar ve SSH aracılığıyla koordine edilen [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) çok yollu TCP birleştirmesini etkinleştirir.
- `--ports <N>`: Birleştirilecek eşzamanlı UDP port sayısı, aralık `1..=8`, varsayılan `4`.
- `--tcp-conns <N>`: TCP geri dönüşü veya `--tcp-only` modundaki eşzamanlı TCP bağlantı sayısı, aralık `1..=6`, varsayılan `3`, tek bir rastgele dinleme portunu paylaşır.
- `--workers <N>`: Hesaplama iş parçacığı sayısı, `0` otomatik atama yapar.
- `--no-pin`: CPU çekirdeği yakınlığını devre dışı bırakır.
- `--cc <MODE>`: Tıkanıklık kontrol modu; seçilebilir: `highspeed` (varsayılan), `smooth`, `balanced`.
- `--compress <LEVEL>`: `zstd` seviyesi; seçilebilir: `auto` (varsayılan), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Kimlik doğrulama ve çıktı

- `--secret <TEXT>`: Doğrudan bağlantı modu için paylaşılan anahtar.
- `--secret-ro`: Salt okunur izinlerle kimlik doğrulama yap.
- `--secret-file <PATH>`: Paylaşılan anahtarı dosyadan oku.
- `--insecure-dev-secret`: Dahili geliştirme anahtarlarına izin ver; yalnızca yerel testler içindir.
- `--json`: Aktarım telemetrisini JSON olarak çıktı verir.
- `-V`, `--version`: Sürüm bilgilerini gösterir.

### Alt komutlar

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Dizi dinle; `--once`, `--max-sessions 1` ile eşdeğerdir.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Bir dizini veya tek bir dosyayı gönder.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Yerel bir dizine çek.
- `sync <LOCAL_DIR> <PEER>`: Çift yönlü senkronizasyon.
- `probe`: Yerel NAT ve arayüz profilini çıktı olarak verir; `--json` ile birlikte kullanılabilir.

## Performans değerlendirme detayları

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Tek makine Criterion mikro testi (macOS arm64): 64 MiB karma yükte tek geçişli FastCDC + BLAKE3 yaklaşık 966 MiB/s; 100.000 düz dizin girdisi ekleme yaklaşık 21,1 ms (4,7 M girdi/s).

${ ./bench/detail.md }
