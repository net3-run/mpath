# Többutasos inkrementális fájl-szinkronizálás

`msync` egy inkrementális szinkronizálásra szolgáló parancssori eszköz, amelyet nagy késleltetésű, véletlenszerű csomagveszteséggel járó és hálózatokon átívelő könyvtármegosztásokra terveztek; beágyazható könyvtárként is használható.

[mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) segítségével hoz létre vezérlőcsatornát, és automatikusan elindítja a távoli oldalon a fogadó komponenst; a kettős halmozású nyilvános hálózaton és a fedőhálózaton négy csatornán egyidejűleg próbál meg áttörést létrehozni. Ha az áttörés sikertelen, [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) többutasos TCP-összegzésére vált, és DPLPMTUD segítségével adaptívan feltérképezi az útvonal MTU-ját.

Az adatcsatorna FastCDC-alapú tartalomdarabolást, tartományösszegzéses összehasonlítást, nulla RTT-s inkrementális közvetlen továbbítást és nullamásolásos `Bytes`-keretfolyamot használ, miközben a tényleges vonalsebességhez igazodva adaptívan áttetszően alkalmazza a `zstd`-t. A könyvtárindex lapos, rendezett táblázatból és prefixösszegzésekből áll; a nagy fájlok darabolását, a BLAKE3-gyökér-összegzést és a darabösszegzéseket egyetlen leolvasási menetben végzi el.

## Teljesítmény-összehasonlítás

${ ./bench/overview.md }

## Telepítés

A klienst és a távoli fogadót egyaránt telepíteni kell `msync`-el. Ha a távoli oldalon nincs telepítve, a parancssor `127`-es kilépési kódot és telepítési utasítást ad vissza:

```bash
cargo install msync
```

Ha csak aszinkron inkrementális szinkronizálási könyvtárként integrálja, a `Cargo.toml` fájlban letilthatja az alapértelmezett `cli` funkciót (`default-features = false`).

## Használat

A helyparaméterek szintaxisa megegyezik a gyakori könyvtárszinkronizáló eszközökével. Az első SSH-alapú vezérlőcsatorna létrehozása után automatikusan végrehajtja az áttörést és az egyidejű továbbítást:

```bash
# A helyi könyvtár feltöltése a távoli oldalra
msync -avz ./src user@host:/srv/assets

# Az inkrementális terv előnézete, a napló- és ideiglenes fájlok kizárásával
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# A távoli oldalról történő lekérés a helyi könyvtárba
msync -avz user@host:/srv/assets ./dst
```

A közvetlen csatlakozási mód több UDP-portot figyel a távoli oldalon; a kliensnek csak egyetlen belépési címet kell megadnia, mivel a kézfogás során a kapcsolat automatikusan kiterjed az összes portra:

```bash
# Figyelés a távoli oldalon; a :0 esetén a rendszer kioszt egy portot, amelyet a munkamenetek között változatlanul megtart
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Feltöltés, lekérés vagy kétirányú szinkronizálás
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# A helyi NAT-típus, valamint a kettős halmozású és fedőhálózati jelölt címek feltérképezése
msync probe
msync probe --json
```

### Beágyazható könyvtár

```rust
//! Példa arra, hogyan használhatók egy egyszálú `hio` futtatókörnyezetben a `StandaloneSecretAuth`, a `bind_listener`, a `serve_conn` és a `run_pull` helyi visszahurok-lekérési szinkronizáláshoz.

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

## Biztonság

A közvetlen UDP/TCP módhoz kötelező megadni a megosztott titkos kulcsot (`--secret` vagy `--secret-file`); hiányában közvetlenül hibaüzenet jelenik meg, és a program kilép, anélkül, hogy visszatérne a beépített alapértelmezéshez. Kizárólag helyi teszthez használható az `--insecure-dev-secret`. Ha a könyvtárhívás nem állítja be a `SyncConfig::session_key` értéket, figyelmeztetés jelenik meg, és a nyilvános fejlesztési kulcs kerül használatra; termelési környezetben ezt kifejezetten meg kell adni.

Az adatcsatorna a munkamenetkulcsból származtatott, irányított AES-256-GCM titkosítást alkalmaz, csomagonkénti ellenőrzéssel és újraküldés-védelemmel; a meghamisított vagy hamisított vezérlőkeretek már a dekódolás szakaszában elutasításra kerülnek. A kulcsokat a `Debug`-kimenetből kitakarták, felszabadításukkor pedig nullázzák.

A lemezre írási útvonal feloldásakor a szinkronizált gyökérkönyvtár fájlleíróját használják horgonypontként: Linux esetén elsődlegesen az `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` kerül alkalmazásra, egyéb Unix-rendszerek pedig lépésről lépésre `O_NOFOLLOW`-al ellenőriznek, megakadályozva a szimbolikus linkekkel történő kijátszást. Az ellenőrzés és az útvonal szerinti későbbi megnyitás között továbbra is létezik egyidejű csereablak; a TOCTOU kockázat teljes kiküszöböléséhez a lemezolvasást és -írást teljes mértékben fd-alapú relatív műveletekre kell átállítani, ami egy későbbi fejlesztési feladat.

## Állapotgyorsítótár

A szinkronizált gyökérkönyvtár `.msync/` mappája tárolja a darabindexeket és a szinkronizálási alapot, így kihagyhatók a meg nem változott fájlok. Az állapotfájl 16 bájtos ellenőrző végjegyet tartalmaz; írás után szinkronizálva kerül lemezre, majd a szülőkönyvtár frissítése is megtörténik. Leállás vagy fájlszakadás miatt sérült gyorsítótárat betöltéskor elvetik, és az állapotot az első szinkronizáláskor újra felépítik.

Ugyanabban a könyvtárban egyszerre csak egyetlen írási munkamenet engedélyezett: a `.msync/state.lock` fájlt a `File::try_lock` foglalja le, így a második író azonnal hibát kap. Bemutató módban ez a mappa nem jön létre.

## Paraméterek

### Általános paraméterek

- `-a`, `--archive`: archívum-szinkronizálási előbeállítás; kompatibilitási jelölő, amely engedélyezi a könyvtárak rekurzív szinkronizálását.
- `-r`, `--recursive`: rekurzív könyvtárbeolvasás (alapértelmezés szerint engedélyezve).
- `-z`: a `zstd`-alapú továbbítási tömörítés előbeállításának engedélyezése.
- `-v`, `--verbose`: részletes továbbítási statisztikák kiírása.
- `-q`, `--quiet`: a nem hibaüzenetek elfojtása.
- `-P`, `--progress`: a továbbítási előrehaladás telemetriai adatainak kiírása.
- `-n`, `--dry-run`: a szinkronizálási terv próbaüzemű végrehajtása, lemezfájlok írása vagy törlése nélkül.
- `--stall-timeout <SECS>`: ha az adott másodpercen belül nem érkezik inkrementális bájtok, vagy a lemezírás ennyi ideig nem frissül, a művelet megszakad (alapértelmezés `60`, `0` esetén letiltva).
- `--exclude <PATTERN>`: útvonalak kizárása wildcard-minták alapján; többször is megadható.
- `--subdir <PATH>`: a szinkronizálás tartományának korlátozása egy relatív alkönyvtárra.
- `--no-gitignore`: a `.gitignore` fájl figyelmen kívül hagyása.
- `--ignore-file <PATH>`: egyéni figyelmen kívül hagyási szabályok fájljának megadása.
- `--delete`: törlési műveletek szinkronizálása a másik oldallal.
- `--conflict <POLICY>`: ütközéskezelési szabályzat; választható a `newest` (alapértelmezés) vagy a `keep-both`.
- `--watch`: folyamatos figyelés a fájlrendszer módosításai után, és inkrementális szinkronizálás.

### Továbbítás és csatlakozás

- `-p`, `--ssh-port <PORT>`: az SSH-csatlakozás portjának felülírása.
- `-i`, `--identity <KEY_PATH>`: SSH-privátkulcs megadása; többször is megadható.
- `--remote-bin <BIN>`: a távoli oldalon futó `msync` elérési útja; alapértelmezés `msync`.
- `--strict-host-key <POLICY>`: SSH-gépházkulcs-kezelési szabályzat; választható az `accept-new` (alapértelmezés), a `strict` vagy az `insecure`.
- `--tcp-only`: az UDP-áttörés kihagyása; az SSH-koordináció mellett engedélyezi a [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) többutasos TCP-összegzését.
- `--ports <N>`: az összegzéshez használt egyidejű UDP-portok száma, `1..=8` tartományban; alapértelmezés `4`.
- `--tcp-conns <N>`: a TCP-visszaesés vagy a `--tcp-only` esetén használt egyidejű TCP-kapcsolatok száma, `1..=6` tartományban; alapértelmezés `3`, amelyek egyetlen véletlenszerűen kiválasztott figyelőportot osztanak meg.
- `--workers <N>`: a számítási szálak száma; `0` esetén automatikusan kerül kiosztásra.
- `--no-pin`: a CPU-magokhoz való kötési affinitás letiltása.
- `--cc <MODE>`: torlatságszabályozási mód; választható: `highspeed` (alapértelmezett), `smooth`, `balanced`.
- `--compress <LEVEL>`: `zstd` tömörítési szint; választható: `auto` (alapértelmezett), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Hitelesítés és kimenet

- `--secret <TEXT>`: közvetlen csatlakozási módhoz megosztott titkos kulcs.
- `--secret-ro`: csakolvasási jogosultsággal történő hitelesítés.
- `--secret-file <PATH>`: megosztott titkos kulcs beolvasása fájlból.
- `--insecure-dev-secret`: a beépített fejlesztési titkos kulcs engedélyezése, kizárólag helyi tesztekhez.
- `--json`: továbbítási telemetria JSON kimenetben.
- `-V`, `--version`: a verzióinformációk megjelenítése.

### Alparancsok

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: könyvtár figyelése; a `--once` megegyezik a `--max-sessions 1`-gyel.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: könyvtár vagy egyetlen fájl feltöltése.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: letöltés a helyi könyvtárba.
- `sync <LOCAL_DIR> <PEER>`: kétirányú szinkronizálás.
- `probe`: a helyi NAT- és interfészprofil kiírása; a `--json` opcióval együtt használható.

## Teljesítményértékelés részletei

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Egyedi gép Criterion mikrobenchmark (macOS arm64): 64 MiB vegyes terhelésű egyetlen FastCDC + BLAKE3 futás kb. 966 MiB/s; 100 000 lapos indexbejegyzés beszúrása kb. 21,1 ms (4,7 M bejegyzés/s).

${ ./bench/detail.md }
