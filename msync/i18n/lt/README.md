# Daugelio kelių failų inkrementinė sinchronizacija

`msync` – tai inkrementinės sinchronizacijos komandinės eilutės įrankis, skirtas veikti didelės delsos, atsitiktinių paketų praradimų ir skirtingų tinklų katalogų platinimo sąlygomis; jį taip pat galima naudoti kaip integruojamą biblioteką.

Jis per [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) sukuria valdymo kanalą ir nuotoliniame gale automatiškai paleidžia priėmėją, o tada per dviejų stekų viešąjį tinklą bei dangos tinklo keturis kanalus vienu metu atlieka tuneliavimo bandymus ir perduoda duomenis; tuneliavimui nepavykus, grįžtama prie [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) daugialypės TCP agregacijos ir naudojamas DPLPMTUD, adaptiškai tiriantis kelio MTU.

Duomenų perdavimo sluoksnyje naudojami FastCDC turinio skaidymas, intervalų santraukų palyginimas, nulinio RTT inkrementinis tiesioginis siuntimas ir nulinio kopijavimo `Bytes` kadrų srautas, o `zstd` skaidrumas adaptiškai pritaikomas pagal realų linijos spartą. Katalogų indeksas yra plokščias surūšiuotas sąrašas su prefiksų santraukomis; didelių failų skaidymas, BLAKE3 šaknų maišos ir skaidinių santraukos apskaičiuojami vienu disku skaitymo praeigiu.

## Našumo palyginimas

${ ./bench/overview.md }

## Diegimas

Klientas ir nuotolinis priėmėjas turi turėti įdiegtą `msync`. Jei nuotoliniame gale ji neįdiegta, komandinė eilutė grąžina išeigos kodą `127` ir rodo diegimo informaciją:

```bash
cargo install msync
```

Jei biblioteka integruojama tik kaip asinchroninės inkrementinės sinchronizacijos komponentas, `Cargo.toml` galima išjungti numatytąjį `cli` bruožą (`default-features = false`).

## Naudojimas

Pozicinių parametrų sintaksė sutampa su įprastų katalogų sinchronizavimo įrankių. Pirmą kartą per SSH sukūrus valdymo kanalą, automatiškai atliekami tuneliavimo bandymai ir pradeda vykti lygiagretus perdavimas:

```bash
# Vietinio katalogo nusiuntimas į nuotolinę vietą
msync -avz ./src user@host:/srv/assets

# Inkrementinio plano peržiūra ir žurnalų bei laikinų failų išskirtis
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Failų ištraukimas iš nuotolinės vietos į vietinį katalogą
msync -avz user@host:/srv/assets ./dst
```

Tiesioginio jungimo režime nuotolinis gale klausosi kelių UDP prievadų, o klientui pakanka nurodyti vieną įėjimo adresą – derinimo etape sąrašas automatiškai išplečiamas iki visų prievadų:

```bash
# Klausymas nuotoliniame gale; :0 reiškia, kad prievadą skirs sistema ir ji išliks pastovi visose sesijose
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Siuntimas, ištraukimas arba abipusė sinchronizacija
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Vietinio NAT tipo ir dviejų stekų bei dangos tinklo kandidatų adresų nustatymas
msync probe
msync probe --json
```

### Integruojama biblioteka

```rust
//! Pavyzdys, kaip vieno gijos `hio` vykdomojoje aplinkoje naudojant `StandaloneSecretAuth`, `bind_listener`, `serve_conn` ir `run_pull` atliekama vietinė kilpinė ištraukimo sinchronizacija.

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

## Saugumas

Tiesioginio UDP/TCP jungimo režime būtina pateikti bendrąjį raktą (`--secret` arba `--secret-file`); jo nesant, programa iš karto praneša apie klaidą ir baigiasi, nebesikreipdama į įtaisytą numatytąją reikšmę. Tik vietiniams bandymams galima naudoti `--insecure-dev-secret`. Jei bibliotekos kvietimas nenustato `SyncConfig::session_key`, pateikiamas įspėjimas ir naudojamas viešas kūrimo raktas; gamybos aplinkoje raktas turi būti perduotas aiškiai.

Duomenų perdavimo sluoksnyje pagal sesijos raktą generuojamas kryptinis AES-256-GCM šifravimas, kiekvienas paketas tikrinamas ir apsaugomas nuo atkartojimo; bet kokie pakeisti arba suklastoti valdymo kadrai atmetami jau atšifravimo etape. `Debug` išvestyje raktai maskuojami, o atlaisvinant jų atmintis išvaloma.

Failų kelių diskui išsaugoti analizė grindžiama sinchronizuojamo šaknies katalogo failo deskriptoriumi: Linux pirmiausia naudoja `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, o kitose Unix sistemose pakopomis taikomas `O_NOFOLLOW` patikrinimas, neleidžiantis apeiti apsaugą simbolinėmis nuorodomis. Tarp patikrinimo ir vėlesnio failo atidarymo pagal kelią vis dar lieka konkurencinis pakeitimo langas; norint visiškai pašalinti TOCTOU, diskui rašomus ir iš jo skaitomus veiksmus reikėtų paversti visiškai santykiniais fd operacijomis – tai numatoma tolesnė pertvarka.

## Būsenos talpykla

Sinchronizuojamo šaknies katalogo aplanko `.msync/` saugomi skaidinių indeksai ir sinchronizacijos bazinė linija, kad būtų galima praleisti nepakeistus failus. Būsenos failas turi 16 baitų patikros pabaigos dalį; jį įrašius, duomenys sinchroniškai išsaugomi diske ir atnaujinamas tėvų katalogas; dėl elektros dingimo ar failo apkarpymo sugadinta talpykla įkeliant atmetama ir atkuriamos iš naujo, kaip per pirmąją sinchronizaciją.

Viename kataloge vienu metu leidžiama tik viena rašymo sesija: `.msync/state.lock` užimamas naudojant `File::try_lock`, todėl antrasis bandantis rašyti subjektas iš karto gauna klaidą. Demonstraciniame režime šis aplankas nesukuriamas.

## Parametrai

### Bendrieji parametrai

- `-a`, `--archive`: archyvavimo sinchronizacijos išankstinis nustatymas ir suderinamumo žyma, įjungianti katalogų rekursiją.
- `-r`, `--recursive`: katalogų rekursinis nuskaitymas (įjungtas pagal numatymą).
- `-z`: `zstd` perdavimo suspaudimo išankstinio nustatymo įjungimas.
- `-v`, `--verbose`: išsamios perdavimo statistikos išvedimas.
- `-q`, `--quiet`: ne klaidų informacijos slopinimas.
- `-P`, `--progress`: perdavimo progreso telemetrijos išvedimas.
- `-n`, `--dry-run`: sinchronizacijos plano demonstravimas, nerasant ir neištrinant failų diske.
- `--stall-timeout <SECS>`: jei per nurodytas sekundes nepasiekiami jokie inkrementiniai baitai arba neįvyksta rašymas į diską, operacija nutraukiama (pagal numatymą `60`, `0` – išjungta).
- `--exclude <PATTERN>`: kelių išskirtis pagal žaidimo simbolius; parametrą galima nurodyti kelis kartus.
- `--subdir <PATH>`: sinchronizavimo srities apribojimas santykiniu subkatalogu.
- `--no-gitignore`: `.gitignore` failo neskaitymas.
- `--ignore-file <PATH>`: pasirinktinio ignoravimo taisyklių failo nurodymas.
- `--delete`: šalinimo operacijų sinchronizavimas su kita puse.
- `--conflict <POLICY>`: konfliktų sprendimo politika; galimos reikšmės `newest` (pagal numatymą) arba `keep-both`.
- `--watch`: nuolatinis failų sistemos pakeitimų stebėjimas ir inkrementinė sinchronizacija.

### Perdavimas ir jungimas

- `-p`, `--ssh-port <PORT>`: SSH jungties prievado pakeitimas.
- `-i`, `--identity <KEY_PATH>`: SSH privataus rakto nurodymas; parametrą galima nurodyti kelis kartus.
- `--remote-bin <BIN>`: nuotoliniame gale vykdomo `msync` kelias; pagal numatymą `msync`.
- `--strict-host-key <POLICY>`: SSH hosto rakto politika; galimos reikšmės `accept-new` (pagal numatymą), `strict` arba `insecure`.
- `--tcp-only`: UDP tuneliavimo praleidimas ir, koordinuojant per SSH, [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) daugialypės TCP agregacijos įjungimas.
- `--ports <N>`: konkurencinių UDP prievadų agregacijos skaičius, intervalas `1..=8`, pagal numatymą `4`.
- `--tcp-conns <N>`: konkurencinių TCP jungčių skaičius TCP atsarginiu atveju arba naudojant `--tcp-only`, intervalas `1..=6`, pagal numatymą `3`; visos jungtys naudoja vieną atsitiktinį klausymosi prievadą.
- `--workers <N>`: skaičiavimo gijų skaičius; `0` reiškia automatinį priskyrimą.
- `--no-pin`: procesoriaus gijų pririšimo prie branduolių išjungimas.
- `--cc <MODE>`: užgulimo valdymo režimas; galima pasirinkti `highspeed` (numatytasis), `smooth` arba `balanced`.
- `--compress <LEVEL>`: `zstd` gnybos lygis; galima pasirinkti `auto` (numatytasis), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` arba `high`.

### Autentifikavimas ir išvestis

- `--secret <TEXT>`: bendras raktas tiesioginio ryšio režimui.
- `--secret-ro`: autentifikavimas tik skaitymo teisėmis.
- `--secret-file <PATH>`: bendro rakto skaitymas iš failo.
- `--insecure-dev-secret`: leidžia naudoti integruotą kūrimo raktą, skirtą tik vietiniams bandymams.
- `--json`: perdavimo telemetrijos duomenų išvedimas JSON formatu.
- `-V`, `--version`: versijos informacijos rodymas.

### Subkomandos

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: stebimas katalogas; `--once` yra lygiavertė `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: katalogo arba atskiro failo nusiuntimas.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: duomenų atsisiuntimas į vietinį katalogą.
- `sync <LOCAL_DIR> <PEER>`: abipusė sinchronizacija.
- `probe`: vietinio NAT ir sąsajos informacijos išvedimas; galima naudoti kartu su `--json`.

## Išsamūs našumo vertinimo duomenys

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Vieno kompiuterio Criterion mikrobandomoji (macOS arm64): vienas 64 MiB mišrios apkrovos ciklas su FastCDC + BLAKE3 pasiekia maždaug 966 MiB/s; 100 tūkst. plokščių indeksų įrašų įterpimas trunka maždaug 21,1 ms (4,7 M įrašų/s).

${ ./bench/detail.md }
