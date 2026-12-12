# Çoxyollu artımlı fayl sinxronizasiyası

`msync` yüksək gecikmə, təsadüfi paket itkisi və şəbəkələrarası kataloq paylanmasına uyğunlaşdırılmış artımlı sinxronizasiya əmr xətti alətidir; həmçinin inteqrasiya oluna bilən kitabxana kimi istifadə edilə bilər.

O, [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) vasitəsilə idarəetmə kanalı yaradır və uzaq tərəfdə qəbul edici tərəfi avtomatik işə salır; iki yığamlı açıq internet və örtük şəbəkəsi üzrə dörd kanal vasitəsilə eyni vaxtda nüfuzetmə ötürməsi həyata keçirir. Nüfuzetmə uğursuz olduqda [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) çoxyollu TCP aqreqasiyasına keçir və DPLPMTUD vasitəsilə yolun MTU-sunu adaptiv şəkildə ölçür.

Məlumat ötürməsində FastCDC ilə məzmunun bloklara bölünməsi, diapazon xülasələrinin müqayisəsi, sıfır RTT artımlı birbaşa itələmə və sıfır köçürməli `Bytes` çərçivə axınından istifadə olunur; `zstd` şəffaf ötürməsi real xətt sürətinə uyğun adaptiv şəkildə tənzimlənir. Kataloq indeksi yassı sıralanmış cədvəl və prefiks xülasələrindən ibarətdir; böyük faylların bloklara bölünməsi, BLAKE3 kök həşləri və blok xülasələri diskin bir dəfə oxunması ərzində tamamlanır.

## Performans müqayisəsi

${ ./bench/overview.md }

## Quraşdırma

Həm istemçi, həm də uzaq qəbul edici tərəfə `msync` quraşdırılmalıdır. Uzaq tərəfdə quraşdırılmadıqda, əmr xətti `127` çıxış kodu və quraşdırma göstərişini qaytarır:

```bash
cargo install msync
```

Yalnız asinxron artımlı sinxronizasiya kitabxanası kimi inteqrasiya edilərkən `Cargo.toml` faylında standart `cli` xüsusiyyətini söndürmək olar (`default-features = false`).

## İstifadə

Mövqe parametrlərinin sintaksisi adi kataloq sinxronizasiya alətləri ilə eynidir. SSH vasitəsilə idarəetmə kanalı ilk dəfə yaradıldıqdan sonra nüfuzetmə və eyni vaxtlı ötürmə avtomatik olaraq tamamlanır:

```bash
# Yerli kataloqu uzaq tərəfə itələyin
msync -avz ./src user@host:/srv/assets

# Artımlı planı əvvəlcədən nəzərdən keçirin, jurnal və müvəqqəti faylları istisna edin
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Uzaq tərəfdən yerli kataloqa çəkin
msync -avz user@host:/srv/assets ./dst
```

Birbaşa bağlantı rejimi uzaq tərəfdə bir neçə UDP portunda dinləmə aparır; istemçiyə yalnız bir giriş ünvanı lazımdır, əl sıxma mərhələsində bağlantı avtomatik olaraq bütün portlara genişlənir:

```bash
# Uzaq tərəfdə dinləmə; :0 portu sistem tərəfindən təyin edilir və sessiyalar arasında sabit saxlanılır
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Itələyin, çəkin və ya iki tərəfli sinxronizasiya edin
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Yerli NAT növünü və iki yığamlı/örtük şəbəkə namizəd ünvanlarını müəyyənləşdirin
msync probe
msync probe --json
```

### Kitabxana kimi inteqrasiya

```rust
//! Tək iplikli `hio` işçisində `StandaloneSecretAuth`, `bind_listener`, `serve_conn` və `run_pull` vasitəsilə yerli döngəvi çəkmə sinxronizasiyası nümunəsi.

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

## Təhlükəsizlik

Birbaşa UDP/TCP rejimləri mütləq paylaşılan açar (`--secret` və ya `--secret-file`) təmin etməlidir; açar olmadıqda dərhal xəta verilib çıxış edilir və daxili standart qiymətə keçid baş vermir. Yalnız yerli sınaqlar üçün `--insecure-dev-secret` istifadə oluna bilər. Kitabxana çağırışında `SyncConfig::session_key` təyin edilməzsə, xəbərdarlıq göstərilir və açıq inkişaf açarından istifadə olunur; istehsal mühitində bu açar mütləq aydın şəkildə ötürülməlidir.

Məlumat ötürməsi sessiya açarından törədilən istiqamətli AES-256-GCM şifrələməsi ilə qorunur; hər paket yoxlanılır və təkrar göndərilmədən qorunur. Dəyişdirilmiş və ya saxta idarəetmə çərçivələri şifrəni açma mərhələsində rədd edilir. Açarlar `Debug` çıxışında maskalanır və sərbəst buraxıldıqda sıfırlanır.

Fayl sisteminə yazma yolları sinxronizasiya kök kataloqunun fayl təsvirçisindən başlanaraq həll edilir: Linux-da əvvəlcə `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` istifadə olunur, digər Unix sistemlərində isə `O_NOFOLLOW` ilə pillə-pillə yoxlama aparılır ki, simvolik keçidlərin kataloqdan çıxması önlənsin. Yoxlama ilə sonrakı yol üzrə açma arasındakı vaxt fasiləsi hələ də eyni vaxtda əvəzetməyə imkan verir. TOCTOU riskini tam aradan qaldırmaq üçün fayl sisteminə oxu-yazma əməliyyatlarının tamamilə fd-nin nisbi əməliyyatlarına keçirilməsi lazımdır; bu, sonrakı dəyişikliklərdən biridir.

## Vəziyyət keşləri

Sinxronizasiya kök kataloqundakı `.msync/` qovluğu blok indekslərini və sinxronizasiya baz xəttini saxlayaraq dəyişməmiş faylların keçilməsinə imkan verir. Vəziyyət faylları 16 bayt yoxlama sonluğuna malikdir; yazıldıqdan sonra sinxron şəkildə diskiyə yazılır və üst kataloq yenilənir. Elektrik kəsilməsi və ya faylın yarımçıq qalması halında keş yüklənərkən atılır və ilk sinxronizasiya əsasında yenidən qurulur.

Eyni kataloqda eyni vaxtda yalnız bir yazma sessiyasına icazə verilir: `.msync/state.lock` faylı `File::try_lock` vasitəsilə ələ keçirilir və ikinci yazma cəhdi dərhal xəta ilə başa çatır. Simulyasiya rejimində bu qovluq yaradılmır.

## Parametrlər

### Ümumi parametrlər

- `-a`, `--archive`: Arxiv sinxronizasiyası önayarması; uyğunluq işarəsidir və kataloqların rekursiv sinxronizasiyasını aktivləşdirir.
- `-r`, `--recursive`: Kataloqları rekursiv şəkildə skan edir (standart olaraq aktivdir).
- `-z`: `zstd` ötürmə sıxışdırması önayarmasını aktivləşdirir.
- `-v`, `--verbose`: Ötürmə statistikası haqqında ətraflı məlumat çıxarır.
- `-q`, `--quiet`: Xəta olmayan çıxışları yatırır.
- `-P`, `--progress`: Ötürmə irəliləyişi telemetriyası çıxarır.
- `-n`, `--dry-run`: Sinxronizasiya planını simulyasiya edir, lakin diskə fayl yazmır və silmir.
- `--stall-timeout <SECS>`: Müəyyən edilmiş saniyə ərzində heç bir artımlı bayt gəlmədikdə və ya diske yazma baş vermədikdə əməliyyatı dayandırır (standart `60`, `0` söndürür).
- `--exclude <PATTERN>`: Wildcard nümunəsinə uyğun yolları istisna edir; bir neçə dəfə təyin oluna bilər.
- `--subdir <PATH>`: Sinxronizasiya diapazonunu müəyyən nisbi alt kataloqla məhdudlaşdırır.
- `--no-gitignore`: `.gitignore` faylını oxumur.
- `--ignore-file <PATH>`: Fərdi göz ardıetmə qaydaları faylını təyin edir.
- `--delete`: Silmə əməliyyatını qarşı tərəfə sinxronizasiya edir.
- `--conflict <POLICY>`: Ziddiyyətlərin həlli siyasəti; `newest` (standart) və ya `keep-both` seçilə bilər.
- `--watch`: Fayl sisteminin dəyişikliklərini davamlı izləyir və artımlı sinxronizasiya edir.

### Ötürmə və bağlantı

- `-p`, `--ssh-port <PORT>`: SSH bağlantı portunu əvəz edir.
- `-i`, `--identity <KEY_PATH>`: SSH şəxsi açarını təyin edir; bir neçə dəfə göstərilə bilər.
- `--remote-bin <BIN>`: Uzaq tərəfdə işlədilən `msync` yolunu təyin edir; standart `msync`dir.
- `--strict-host-key <POLICY>`: SSH host açarı siyasəti; `accept-new` (standart), `strict` və ya `insecure` seçilə bilər.
- `--tcp-only`: UDP nüfuzetməsini keçib atır və SSH vasitəsilə [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) çoxyollu TCP aqreqasiyasını aktivləşdirir.
- `--ports <N>`: Aqreqasiya ediləcək eyni vaxtlı UDP portlarının sayı; aralıq `1..=8`, standart `4`.
- `--tcp-conns <N>`: TCP ehtiyat rejimində və ya `--tcp-only` altında eyni vaxtlı TCP bağlantılarının sayı; aralıq `1..=6`, standart `3`; bütün bağlantılar təsadüfi seçilmiş bir dinləmə portunu paylaşır.
- `--workers <N>`: Hesablama ipliklərinin sayı; `0` avtomatik təyin etmə deməkdir.
- `--no-pin`: CPU nüvələrinə bağlanma afinliyini söndürür.
- `--cc <MODE>`: Tıxacın idarəetmə rejimi; mümkün variantlar: `highspeed` (varsayılan), `smooth`, `balanced`.
- `--compress <LEVEL>`: `zstd` səviyyəsi; mümkün variantlar: `auto` (varsayılan), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Təsdiqləmə və çıxış

- `--secret <TEXT>`: Birbaşa bağlantı rejimi üçün ortaq açar.
- `--secret-ro`: Yalnız oxuma icazəsi ilə təsdiqləmə.
- `--secret-file <PATH>`: Ortaq açarı fayldan oxu.
- `--insecure-dev-secret`: Daxili inkişaf açarına icazə ver; yalnız lokal sınaqlar üçün.
- `--json`: Ötürmə telemetriyasını JSON formatında çap et.
- `-V`, `--version`: Versiya məlumatlarını göstər.

### Alt əmrlər

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Kataloqu dinlə; `--once` `--max-sessions 1` ilə eyni deməkdir.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Kataloq və ya tək faylı göndər.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Yerli kataloqa endir.
- `sync <LOCAL_DIR> <PEER>`: İkitərəfli sinxronlaşdırma.
- `probe`: Yerli NAT və interfeys profillərini çap et; `--json` ilə birlikdə istifadə oluna bilər.

## Performans qiymətləndirməsinin təfərrüatları

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Tək maşında Criterion mikrobench (macOS arm64): 64 MiB qarışıq yükləmənin bir keçidində FastCDC + BLAKE3 təxminən 966 MiB/s; 100 min yastı indeks daxil etməsi təxminən 21,1 ms (4,7 M ədəd/s).

${ ./bench/detail.md }
