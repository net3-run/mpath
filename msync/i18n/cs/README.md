# Vícecestná inkrementální synchronizace souborů

`msync` je příkazový nástroj pro inkrementální synchronizaci určený pro vysokou latenci, náhodný úbytek paketů a distribuci adresářů napříč sítěmi. Lze jej také použít jako vestavěnou knihovnu.

Provozuje řídicí kanál prostřednictvím [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) a na vzdáleném konci automaticky spustí příjemce. Přenos probíhá souběžně čtyřmi kanály přes duální veřejný internet a překrývající se síť; selže-li průraz, přepne se na vícecestnou agregaci TCP pomocí [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) a pomocí DPLPMTUD adaptivně zjišťuje MTU cesty.

Datová vrstva využívá rozdělování obsahu pomocí FastCDC, porovnávání rozsahových souhrnů, inkrementální přímý přenos s nulovým RTT a tok rámčků `Bytes` bez kopírování, přičemž adaptivně propouští data s kompresí `zstd` při skutečné rychlosti linky. Index adresářů tvoří plochá seřazená tabulka spolu s prefixovými souhrny; velké soubory se rozdělují na bloky a jejich kořenové hashe BLAKE3 i souhrny bloků se vypočítávají během jediného průchodu diskem.

## Porovnání výkonu

${ ./bench/overview.md }

## Instalace

Klient i vzdálený příjemce musí mít nainstalovaný `msync`. Pokud na vzdáleném konci není nainstalován, příkazový řádek vrátí výstupní kód `127` a zobrazí pokyny k instalaci:

```bash
cargo install msync
```

Při integraci pouze jako knihovna pro asynchronní inkrementální synchronizaci lze v `Cargo.toml` vypnout výchozí funkci `cli` (pomocí `default-features = false`).

## Použití

Syntaxe polohových parametrů je shodná s běžnými nástroji pro synchronizaci adresářů. Po prvním vytvoření řídicího kanálu přes SSH se automaticky provede průraz a zahájí souběžný přenos:

```bash
# Odešlete místní adresář na vzdálený konec
msync -avz ./src user@host:/srv/assets

# Zobrazte plán inkrementální synchronizace a vylučte protokoly a dočasné soubory
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Stáhněte obsah ze vzdáleného konce do místního adresáře
msync -avz user@host:/srv/assets ./dst
```

V režimu přímého spojení vzdálený konec naslouchá na více portech UDP. Klient potřebuje pouze jednu vstupní adresu a během fáze navázání spojení se automaticky rozšíří na všechny porty:

```bash
# Naslouchání na vzdáleném konci; :0 přiřadí systém port a udrží jej během relace
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Odesílání, stahování nebo obousměrná synchronizace
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Zjištění typu místního NAT a kandidátních adres pro duální internet/pokrývající síť
msync probe
msync probe --json
```

### Vestavěná knihovna

```rust
//! Ukázka použití `StandaloneSecretAuth`, `bind_listener`, `serve_conn` a `run_pull` k místní smyčkové synchronizaci stahování v jednom vlákně běhového prostředí `hio`.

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

## Zabezpečení

Režimy přímého spojení přes UDP/TCP vyžadují sdílený klíč (`--secret` nebo `--secret-file`). Bez něj program okamžitě ukončí práci s chybou a již se nevrátí k vestavěné výchozí hodnotě. Pro místní testování lze použít `--insecure-dev-secret`. Pokud knihovna při volání nezadá `SyncConfig::session_key`, vydá upozornění a použije veřejný vývojářský klíč; v produkčním prostředí musí být klíč zadán explicitně.

Datová vrstva odvozuje z klíče relace směrově orientované šifrování AES-256-GCM, ověřuje každý paket a chrání proti jeho opětovnému přehrání. Změněné nebo padělané řídicí rámce jsou odmítnuty již během dešifrování. Klíče jsou ve výstupu `Debug` maskovány a po uvolnění smazány.

Analýza cest pro zápis na disk používá jako referenční bod popisovač souboru kořenového adresáře synchronizace: Linux upřednostňuje `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, zatímco ostatní systémy Unix postupně ověřují `O_NOFOLLOW`, aby zabránily úniku prostřednictvím symbolických odkazů. Mezi ověřením a následným otevřením souboru podle cesty stále existuje okno pro souběžnou výměnu. K úplnému odstranění problému TOCTOU je nutné změnit operace čtení a zápisu na disk tak, aby pracovaly výhradně relativně k popisovačům souborů; to je plánovaná budoucí úprava.

## Mezipaměť stavu

Adresář `.msync/` v kořenovém adresáři synchronizace ukládá indexy bloků a výchozí bod synchronizace, aby bylo možné přeskočit nezměněné soubory. Soubory stavu mají na konci 16byteovou kontrolní sumu; po zápisu se synchronizují s diskem a aktualizuje se jejich nadřazený adresář. Mezipaměť poškozená výpadkem napájení nebo oříznutím se při načítání zahodí a obnoví se jako při první synchronizaci.

Pro stejný adresář je současně povolena pouze jedna zápisová relace: soubor `.msync/state.lock` se získává pomocí `File::try_lock` a druhý zápisovatel okamžitě narazí na chybu. Režim simulace tento adresář nevytváří.

## Parametry

### Obecné parametry

- `-a`, `--archive`: předvolba archivní synchronizace, značka kompatibility, která povoluje rekurzivní zpracování adresářů.
- `-r`, `--recursive`: rekurzivní skenování adresářů (výchozí nastavení).
- `-z`: povolí předvolbu komprese přenosu pomocí `zstd`.
- `-v`, `--verbose`: zobrazí podrobné statistiky přenosu.
- `-q`, `--quiet`: potlačí výstup, který není chybou.
- `-P`, `--progress`: zobrazí telemetrii průběhu přenosu.
- `-n`, `--dry-run`: provede simulaci plánu synchronizace bez zápisu nebo odstraňování souborů na disku.
- `--stall-timeout <SECS>`: ukončí přenos, pokud po zadaný počet sekund nepřijdou žádná inkrementální data nebo nedojde k zápisu na disk (výchozí `60`, `0` zakazuje).
- `--exclude <PATTERN>`: vyloučí cesty podle vzoru se zástupnými znaky; lze uvést opakovaně.
- `--subdir <PATH>`: omezí rozsah synchronizace na relativní podadresář.
- `--no-gitignore`: nepřečte soubor `.gitignore`.
- `--ignore-file <PATH>`: určí vlastní soubor pravidel ignorování.
- `--delete`: synchronizuje operace odstranění na protější straně.
- `--conflict <POLICY>`: určí řešení konfliktů; možné hodnoty jsou `newest` (výchozí) nebo `keep-both`.
- `--watch`: průběžně sleduje změny v souborovém systému a provádí inkrementální synchronizaci.

### Přenos a připojení

- `-p`, `--ssh-port <PORT>`: přepíše port SSH připojení.
- `-i`, `--identity <KEY_PATH>`: určí SSH soukromý klíč; lze uvést opakovaně.
- `--remote-bin <BIN>`: určí cestu k `msync` spouštěnému na vzdáleném konci; výchozí hodnota je `msync`.
- `--strict-host-key <POLICY>`: určí zásady pro SSH klíče hostitele; možné hodnoty jsou `accept-new` (výchozí), `strict` nebo `insecure`.
- `--tcp-only`: přeskočí průraz UDP a po koordinaci přes SSH povolí vícecestnou agregaci TCP pomocí [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: počet souběžných UDP portů pro agregaci, v rozmezí `1..=8`; výchozí hodnota je `4`.
- `--tcp-conns <N>`: počet souběžných TCP připojení při přechodu na TCP nebo při použití `--tcp-only`, v rozmezí `1..=6`; výchozí hodnota je `3` a všechna sdílejí jeden náhodně vybraný naslouchací port.
- `--workers <N>`: určí počet výpočetních vláken; `0` znamená automatické přiřazení.
- `--no-pin`: vypne vazbu vláken na konkrétní jádra procesoru.
- `--cc <MODE>`: Režim řízení přetížení, volitelné hodnoty: `highspeed` (výchozí), `smooth`, `balanced`.
- `--compress <LEVEL>`: Úroveň `zstd`, volitelné hodnoty: `auto` (výchozí), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Ověřování a výstup

- `--secret <TEXT>`: Sdílený klíč pro režim přímého spojení.
- `--secret-ro`: Ověření s oprávněním pouze ke čtení.
- `--secret-file <PATH>`: Načtení sdíleného klíče ze souboru.
- `--insecure-dev-secret`: Povolení vestavěného vývojářského klíče, určeno pouze pro lokální testování.
- `--json`: Výstup telemetrických dat přenosu ve formátu JSON.
- `-V`, `--version`: Zobrazení informací o verzi.

### Podpříkazy

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Server pro adresář; `--once` je ekvivalent `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Odeslání adresáře nebo jednotlivého souboru.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Stažení do místního adresáře.
- `sync <LOCAL_DIR> <PEER>`: Obousměrná synchronizace.
- `probe`: Výpis informací o místním NATu a rozhraních, lze použít spolu s `--json`.

## Podrobnosti výkonového testování

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Jednoustrojový mikrobenchmark Criterion (macOS arm64): jedno průchodové zpracování 64 MiB smíšené zátěže pomocí FastCDC + BLAKE3 dosahuje přibližně 966 MiB/s; vložení 100 000 položek plochého indexu trvá přibližně 21,1 ms (4,7 M položek/s).

${ ./bench/detail.md }
