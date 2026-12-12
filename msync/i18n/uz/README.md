# Кўп йўналишли инкрементал файл синхронлаш

`msync` — юқори кечикиш, тасодифий пакет йўқотиш ва кўп тармоқли каталогларни тарқатиш учун мўлжалланган инкрементал синхронлаш командаси воситаси; уни ёрмоқ кутубхона сифатида ҳам ишлатиш мумкин.

У [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) орқали бошқарув каналини ўрнатади ва масофали томонда қабул қилувчини автоматик ишга туширади; икки стекали очиқ интернет ва оверлей тармоқдаги тўрт канал орқали бир вақтда туннеллаштириб узатишни амалга оширади. Туннеллаштириш муваффақиятсиз бўлса, [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) кўп йўналишли TCP агрегатлашишга ўтади ва DPLPMTUD ёрдамида йўл MTU қийматини мослашувчан равишда аниқлайди.

Маълумотлар йўналишида FastCDC ёрдамида контентни блоклаш, диапазон суммаларини таққослаш, нол RTT инкрементал тўғридан-тўғри юбориш ва нол кўчиришли `Bytes` кадрлар оқими қўлланади; `zstd` ҳақиқий канал тезлигига мослашиб, тўғридан-тўғри узатилади. Каталог индекси текис тартибланган жадвал ва префикс суммаларидан иборат; катта файлларни блоклаш, BLAKE3 илдиз хэши ва блок суммалари дискни бир марта ўқишдаёқ ҳисоблаб чиқилади.

## Унумдорликни таққослаш

${ ./bench/overview.md }

## Ўрнатиш

Истеъмолчи томони ва масофали қабул қилувчида `msync` бир вақтда ўрнатилган бўлиши керак. Масофали томонда ўрнатилмаган бўлса, командасатр `127` чиқиш коди ва ўрнатиш бўйича кўрсатмани қайтаради:

```bash
cargo install msync
```

Фақат асинхрон инкрементал синхронлаш кутубхонаси сифатида интеграция қилинганда, `Cargo.toml` да стандарт `cli` хусусиятини ўчириш мумкин (`default-features = false`).

## Ишлатиш

Жойлашув параметрлари синтаксиси одатдаги каталог синхронлаш воситалари билан бир хил. Биринчи марта SSH орқали бошқарув канали ўрнатилгандан кейин туннеллаштириш ва параллел узатиш автоматик равишда амалга оширилади:

```bash
# Маҳаллий каталогни масофали томонга юбориш
msync -avz ./src user@host:/srv/assets

# Инкрементал режани кўздан кечириш ва журналлар билан вақтинча файлларни истисно қилиш
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Масофали томондан маҳаллий каталогга олиб келиш
msync -avz user@host:/srv/assets ./dst
```

Тўғридан-тўғри уланиш режимида масофали томон кўп портли UDPни кузатиб туради; истеъмолчи томонга фақат битта кириш манзили керак, муроса босқичида эса уланиш автоматик равишда барча портларга кенгайтирилади:

```bash
# Масофали томонда кузатиш; :0 портни тизимга белгилайди ва сеанслар орасида ўзгармас сақлайди
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Юбориш, олиб келиш ёки икки томонлама синхронлаш
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Маҳаллий NAT тури ва икки стекали/оверлей тармоқ учун номзод манзилларни аниқлаш
msync probe
msync probe --json
```

### Ёрмоқ кутубхона

```rust
//! Битта потокли `hio` ижро муҳитида `StandaloneSecretAuth`, `bind_listener`, `serve_conn` ва `run_pull` ёрдамида маҳаллий қайтариб олиш синхронлашини амалга ошириш кўрсатмаси.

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

## Хавфсизлик

Тўғридан-тўғри UDP/TCP режимларида алмашинувчи калит (`--secret` ёки `--secret-file`) тақдим этилиши шарт; у мавжуд бўлмаса, хато билан дарҳол чиқилади ва ички стандарт қийматга қайтиш амалга оширилмайди. Фақат маҳаллий синовлар учун `--insecure-dev-secret` дан фойдаланиш мумкин. Кутубхона чақирувида `SyncConfig::session_key` белгиланмаган бўлса, огоҳлантириш чиқарилади ва очиқ тадқиқот калити ишлатилади; ишлаб чиқариш муҳитида уни аниқ кўрсатиш шарт.

Маълумотлар йўналиши сеанс калитидан ҳосил қилинган йўналишли AES-256-GCM шифрлаши орқали ҳимояланади; ҳар бир пакет текширилади ва қайта ишлатишга қарши ҳимоя таъминланади. Ўзгартирилган ёки сохта бошқарув кадрлари шифрни очиш босқичидаёқ рад этилади. Калитлар `Debug` чиқарилишида маскланади, эркин қилинганда эса нолга тикланади.

Дискка ёзиш йўлини ажратишда синхронлаш илдиз каталогининг файл дескриптори асос нуқта сифатида ишлатилади: Linux да `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` устунлик қилади, қолган Unix тизимларида эса `O_NOFOLLOW` босқичма-босқич текширилади, бу симболик ҳаволаларнинг ташқарига чиқишига йўл қўймайди. Текширув ва кейинги йўл бўйича файлни очиш орасида ҳали ҳам параллел алмаштириш оралиғи мавжуд; TOCTOU хавфини тўлиқ бартараф этиш учун дискка ёзиш ва ўқишни тўлиқ fd-нисбий амалларга ўтказиш керак, бу кейинги ўзгартириш вазифасидир.

## Ҳолат кэши

Синхронлаш илдиз каталогидаги `.msync/` папкаси блок индекслари ва синхронлаш базасини сақлайди; улар ўзгармаган файлларни ўтказиб юбориш учун ишлатилади. Ҳолат файли 16 байтли текширув сўнгги билан таъминланган; ёзилгандан кейин дискка синхронлаштирилади ва ота-каталог янгиланади. Токнинг узилиши ёки файлнинг кесилиши сабабли бузилган кэш юкланганда ташлаб ташланади ва биринчи синхронлаш асосида қайта тикланади.

Бир каталогда бир вақтда фақат битта ёзиш сеансига рухсат этилади: `.msync/state.lock` файли `File::try_lock` орқали эгалланади, иккинчи ёзувчи эса дарҳол хатога дуч келади. Синов режимида бу папка яратилмайди.

## Параметрлар

### Умумий параметрлар

- `-a`, `--archive`: архив синхронлаш созламаси; мувофиқлик режими белгиси бўлиб, каталогларни рекурсив ишлашни ёқади.
- `-r`, `--recursive`: каталогларни рекурсив сканерлаш (стандарт равишда ёқилган).
- `-z`: `zstd` узатиш сиқилиши созламасини ёқиш.
- `-v`, `--verbose`: узатиш статистикаси тафсилотларини чиқариш.
- `-q`, `--quiet`: хатолардан ташқари чиқаришларни бостириш.
- `-P`, `--progress`: узатиш жараёни телеметриясини чиқариш.
- `-n`, `--dry-run`: синхронлаш режасини синовдан ўтказиш, дискка файл ёзиш ёки ўчириш эмас.
- `--stall-timeout <SECS>`: инкрементал байтлар келмаслиги ёки дискка ёзиш кўрсатилган сон сониядан ортиқ тўхтаб қолса, жараён тўхтатилади (стандарт `60`, `0` — ўчирилган).
- `--exclude <PATTERN>`: паттерн бўйича йўлларни истисно қилиш; бир неча марта кўрсатилиши мумкин.
- `--subdir <PATH>`: синхронлаш доирасини нисбий қуйи каталог билан чеклаш.
- `--no-gitignore`: `.gitignore` файлини ўқимаслик.
- `--ignore-file <PATH>`: ўзига хос эътибордан четда қолдириш қоидалари файлини кўрсатиш.
- `--delete`: ўчириш амалларини қарши томонга синхронлаш.
- `--conflict <POLICY>`: тўқнашувларни ҳал этиш сиёсати; `newest` (стандарт) ёки `keep-both` вариантлари мумкин.
- `--watch`: файлла тизими ўзгаришларини доимий кузатиш ва инкрементал синхронлаш.

### Узатиш ва уланиш

- `-p`, `--ssh-port <PORT>`: SSH уланиш портини алмаштириш.
- `-i`, `--identity <KEY_PATH>`: SSH шахсий калитини кўрсатиш; бир неча марта белгиланиши мумкин.
- `--remote-bin <BIN>`: масофали томонда ижро этиладиган `msync` йўли, стандарт `msync`.
- `--strict-host-key <POLICY>`: SSH хост калити сиёсати; `accept-new` (стандарт), `strict` ёки `insecure` вариантлари мумкин.
- `--tcp-only`: UDP туннеллаштиришни ўтказиб юбориш ва SSH орқали бошқариладиган [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) кўп йўналишли TCP агрегатлашишини ёқиш.
- `--ports <N>`: агрегатланадиган параллел UDP портлари сони, диапазон `1..=8`, стандарт `4`.
- `--tcp-conns <N>`: TCP резерв режими ёки `--tcp-only` даги параллел TCP уланишлари сони, диапазон `1..=6`, стандарт `3`; битта тасодифий кузатиш порти умумий ишлатилади.
- `--workers <N>`: ҳисоблаш потоклари сони, `0` — автоматик белгилаш.
- `--no-pin`: CPU ядроларига боғлаш аффинлигини ўчириш.
- `--cc <MODE>`: Tutilish nazorati rejimi, variantlar: `highspeed` (standart), `smooth`, `balanced`.
- `--compress <LEVEL>`: `zstd` darajasi, variantlar: `auto` (standart), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Autentifikatsiya va chiqarish

- `--secret <TEXT>`: To'g'ridan-to'g'ri ulanish rejimidagi umumiy kalit.
- `--secret-ro`: Faqat o'qish huquqi bilan autentifikatsiya.
- `--secret-file <PATH>`: Fayldan umumiy kalitni o'qish.
- `--insecure-dev-secret`: Ichki rivojlantirish kalitini ruxsat berish, faqat lokal test uchun.
- `--json`: Uzatish telematriyasini JSON formatida chiqarish.
- `-V`, `--version`: Versiya ma'lumotini ko'rsatish.

### Qo'shimcha buyruqlar

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Katalogni kuzatish; `--once` `--max-sessions 1` ga teng.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Katalog yoki yagona faylni yuborish.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Lokal katalogga olib kelish.
- `sync <LOCAL_DIR> <PEER>`: Ikkala yo'nalishda sinxronizatsiya.
- `probe`: Lokal NAT va interfeys profilini chiqarish, `--json` bilan birga ishlatish mumkin.

## Ishlash samaradorligi bahosi tafsilotlari

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Bir kompyuterda Criterion mikrobenchmarker (macOS arm64): 64 MiB aralash yuklama bir o'tish FastCDC + BLAKE3 taxminan 966 MiB/s; 100 ming yassi indeks qatorini kiritish taxminan 21.1 ms (4.7 M qator/s).

${ ./bench/detail.md }
