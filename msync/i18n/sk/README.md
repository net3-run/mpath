# Viaccestná inkrementálna synchronizácia súborov

`msync` je príkazový nástroj na inkrementálnu synchronizáciu určený pre vysoké oneskorenia, náhodné straty paketov a distribúciu priečinkov naprieč sieťami. Možno ho používať aj ako zabudovanú knižnicu.

Pomocou [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) vytvára riadiaci kanál a na vzdialenom konci automaticky spúšťa prijímač. Potom súbežne prenáša dáta cez štyri kanály vytvorené prekonaním NAT-ov pomocou duálneho IPv4/IPv6 verejného internetu a krycej siete. Ak prekonanie NAT-u zlyhá, prepne sa na viaccestnú agregáciu TCP v [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) a pomocou DPLPMTUD adaptívne zisťuje MTU cesty.

Dátová vrstva využíva rozdelenie obsahu podľa FastCDC, porovnávanie rozsahov pomocou súhrnov, inkrementálne priame odosielanie s nulovým RTT a tok rámikov `Bytes` bez kopírovania. Transmisia `zstd` sa adaptívne prispôsobuje skutočnej rýchlosti linky. Index priečinkov pozostáva z plochej zoradenej tabuľky a predponových súhrnov. Rozdelenie veľkých súborov na bloky, výpočet koreňového hashu BLAKE3 aj súhrny jednotlivých blokov sa dokončia počas jediného prečítania disku.

## Porovnanie výkonu

${ ./bench/overview.md }

## Inštalácia

`msync` musí byť nainštalovaný v klientovi aj vo vzdialenom prijímači. Ak na vzdialenom konci nie je nainštalovaný, príkazový riadok vráti kód ukončenia `127` a zobrazí pokyny na inštaláciu:

```bash
cargo install msync
```

Pri integrácii iba ako knižnica pre asynchrónnu inkrementálnu synchronizáciu možno v súbore `Cargo.toml` vypnúť predvolenú funkciu `cli` (pomocou `default-features = false`).

## Používanie

Syntax polohových parametrov je rovnaká ako pri bežných nástrojoch na synchronizáciu priečinkov. Po prvom vytvorení riadiaceho kanála cez SSH sa automaticky dokončí prekonanie NAT-ov a spustí sa súbežná prenosová fáza:

```bash
# Odoslanie miestneho priečinka na vzdialené miesto
msync -avz ./src user@host:/srv/assets

# Náhľad inkrementálneho plánu s vylúčením denníkov a dočasných súborov
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Stiahnutie z vzdialeného miesta do miestneho priečinka
msync -avz user@host:/srv/assets ./dst
```

V režime priameho spojenia vzdialený koniec počúva na viacerých portoch UDP; klient potrebuje iba jednu vstupnú adresu a počas fázy dohadovania sa spojenie automaticky rozšíri na všetky porty:

```bash
# Vzdialené počúvanie; :0 pridelí systém port a udrží ho počas relácie
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Odosielanie, sťahovanie alebo obojsmerná synchronizácia
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Zistenie typu miestneho NAT-u a kandidátskych adries pre duálny IPv4/IPv6 alebo kryciu sieť
msync probe
msync probe --json
```

### Zabudovaná knižnica

```rust
//! Ukážka lokálnej obojsmernej synchronizácie pomocou `StandaloneSecretAuth`, `bind_listener`, `serve_conn` a `run_pull` v jednomvláknovom prostredí `hio`.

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

## Bezpečnosť

Režimy priameho spojenia UDP/TCP vyžadujú zdieľaný kľúč (`--secret` alebo `--secret-file`); ak chýba, program okamžite hlási chybu a ukončí sa bez prepnutia na predvolenú hodnotu. Na lokálne testy možno použiť `--insecure-dev-secret`. Ak volanie knižnice nenastaví `SyncConfig::session_key`, zobrazí sa upozornenie a použije sa verejný vývojársky kľúč; vo výrobnom prostredí sa musí kľúč odovzdať explicitne.

Dátová vrstva odvodzuje z kľúča relácie smerovo orientované šifrovanie AES-256-GCM, overuje každý paket a chráni pred opakovaným prehrávaním; zmenené alebo sfalšované riadiace rámiky sa odmietnu už počas dešifrovania. Kľúče sa v výstupe `Debug` maskujú a po uvoľnení sa vymažú.

Rozlišovanie ciest na disku sa opiera o deskriptor súboru koreňového priečinka synchronizácie: Linux uprednostňuje `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, zatiaľ čo ostatné systémy Unix postupne overujú `O_NOFOLLOW`, aby zabránili úniku cez symbolické odkazy. Medzi overením a následným otvorením súboru podľa cesty stále existuje okno na konkurenčnú výmenu; na úplné odstránenie problému TOCTOU by bolo potrebné prejsť na úplne relatívne operácie čítania a zápisu pomocou fd, čo je plánovaná budúca úprava.

## Vyrovnávacia pamäť stavu

Priečinok `.msync/` v koreňovom priečinku synchronizácie uchováva indexy blokov a základný stav synchronizácie, aby bolo možné preskočiť nezmenené súbory. Súbory stavu obsahujú 16-bajtovú kontrolnú koncovku; po zápise sa synchronizujú s diskom a aktualizuje sa ich nadradený priečinok. Vyrovnávacia pamäť poškodená výpadkom napájania alebo orezaním sa pri načítaní zahodí a obnoví sa ako pri prvej synchronizácii.

V rovnakom priečinku môže súčasne prebiehať iba jedna zápisová relácia: súbor `.msync/state.lock` sa získava pomocou `File::try_lock` a druhý zápisovateľ okamžite narazí na chybu. V skúšobnom režime sa tento priečinok nevytvára.

## Parametre

### Všeobecné parametre

- `-a`, `--archive`: predvolené nastavenie archivujúcej synchronizácie, označenie kompatibility a povolenie rekurzívneho prehľadávania priečinkov.
- `-r`, `--recursive`: rekurzívne prehľadávanie priečinkov (predvolene povolené).
- `-z`: povolenie predvoleného kompresného nastavenia `zstd` pre prenos.
- `-v`, `--verbose`: zobrazenie podrobných štatistík prenosu.
- `-q`, `--quiet`: potlačenie výstupu, ktorý nie je chybová správa.
- `-P`, `--progress`: zobrazenie telemetrie priebehu prenosu.
- `-n`, `--dry-run`: simulácia plánu synchronizácie bez zápisu alebo odstraňovania súborov na disku.
- `--stall-timeout <SECS>`: ukončenie operácie, ak počas uvedeného počtu sekúnd neprídu žiadne inkrementálne bajty alebo sa nič nezapíše na disk (predvolene `60`, `0` zakazuje ukončenie).
- `--exclude <PATTERN>`: vylúčenie ciest podľa vzoru so zástupnými znakmi; možno zadať viackrát.
- `--subdir <PATH>`: obmedzenie rozsahu synchronizácie na relatívny podpriečinok.
- `--no-gitignore`: neprečítanie súboru `.gitignore`.
- `--ignore-file <PATH>`: určenie vlastného súboru pravidiel ignorovania.
- `--delete`: synchronizácia operácií odstránenia na druhej strane.
- `--conflict <POLICY>`: riešenie konfliktov; možnosť `newest` (predvolene) alebo `keep-both`.
- `--watch`: nepretržité sledovanie zmien v súborovom systéme a inkrementálna synchronizácia.

### Prenos a pripojenie

- `-p`, `--ssh-port <PORT>`: prekonanie portu pripojenia SSH.
- `-i`, `--identity <KEY_PATH>`: určenie súkromného kľúča SSH; možno zadať viackrát.
- `--remote-bin <BIN>`: cesta k programu `msync` spúšťanému na vzdialenom konci; predvolene `msync`.
- `--strict-host-key <POLICY>`: zásada správania k hostiteľským kľúčom SSH; možnosť `accept-new` (predvolene), `strict` alebo `insecure`.
- `--tcp-only`: preskočenie prekonávania NAT-ov cez UDP a po koordinácii cez SSH povolenie viaccestnej agregácie TCP v [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: počet súbežných UDP portov pre agregáciu, v rozsahu `1..=8`; predvolene `4`.
- `--tcp-conns <N>`: počet súbežných TCP spojení pri prepade na TCP alebo pri použití `--tcp-only`, v rozsahu `1..=6`; predvolene `3`, pričom sa používa jeden náhodne vybraný počúvaný port.
- `--workers <N>`: počet výpočetných vlákien; `0` znamená automatické priradenie.
- `--no-pin`: vypnutie afinity vlákien k konkrétnym jadrám procesora.
- `--cc <MODE>`: režim riadenia preťaženia, dostupné: `highspeed` (predvolené), `smooth`, `balanced`.
- `--compress <LEVEL>`: úroveň `zstd`, dostupné: `auto` (predvolené), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Overenie a výstup

- `--secret <TEXT>`: zdieľaný kľúč pre režim priameho pripojenia.
- `--secret-ro`: overenie s oprávnením iba na čítanie.
- `--secret-file <PATH>`: načítanie zdieľaného kľúča zo súboru.
- `--insecure-dev-secret`: povoľuje vstavaný vývojový kľúč, určené iba na lokálne testovanie.
- `--json`: výstup telemetrie prenosu vo formáte JSON.
- `-V`, `--version`: zobrazenie informácií o verzii.

### Podpríkazy

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: počúvanie adresára; `--once` je ekvivalentné `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: odoslanie adresára alebo jedného súboru.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: stiahnutie do lokálneho adresára.
- `sync <LOCAL_DIR> <PEER>`: obojsmerná synchronizácia.
- `probe`: výstup profilu lokálneho NAT a rozhraní, možno kombinovať s `--json`.

## Podrobnosti hodnotenia výkonu

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Samostatný mikrobenchmark Criterion (macOS arm64): 64 MiB zmiešaná záťaž v jednom prelete FastCDC + BLAKE3 cca 966 MiB/s; vloženie 100 000 položiek plochého indexu cca 21,1 ms (4,7 M položiek/s).

${ ./bench/detail.md }
