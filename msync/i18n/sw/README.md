# Ulinganishaji wa faili za ongezeko kupitia njia nyingi

`msync` ni zana ya amri ya kumstari ya kulinganisha kwa ongezeko iliyolenga latensi ya juu, kupoteza pakiti kwa nasibu na usambazaji wa maabara katika mitandari mbalimbali; pia inaweza kutumika kama maktaba iliyojengewa ndani.

Inaanzisha njia ya udhibiti kupitia [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) na kuzindua kiotomatiki upokeaji upande wa mbali; usafirishaji wa sambamba unatumiwa kupitia njia nne za kufungua (hole punching) kwa kutumia IPv4/IPv6 ya umma na mtandari wa juu. Ikiwa kufungua njia kushindwa, inarudi kwenye [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ya kuunganisha TCP kwa njia nyingi, na kutumia DPLPMTUD kuchunguza MTU ya njia kwa kujilenga.

Upande wa data unatumia ugawaji wa maudhui kwa FastCDC, kulinganisha muhtasari wa masafa, kusafirisha moja kwa moja ongezeko la RTT sifuri na mtiririko wa fremu za `Bytes` bila nakala, huku ukirudumisha `zstd` kwa kasi halisi ya mstari kwa kujilenga. Orodha ya maabara ni jedwali laini lililopangiliwa pamoja na muhtasari wa kiambishi; kugawanya faili kubwa, hesabu hashi ya mizizi ya BLAKE3 na muhtasari wa kila kipande vyote hukamilishwa katika mzunguko mmoja wa kusoma diski.

## Ulinganishaji wa utendaji

${ ./bench/overview.md }

## Ufungaji

Kiwombi na upokeaji wa mbali lazima viwe na `msync` iliyofungwa. Ikiwa haifungwi upande wa mbali, mstari wa amri hurejesha msimbo wa kutoka `127` pamoja na maelekezo ya ufungaji:

```bash
cargo install msync
```

Ikiwa inajengewa ndani tu kama maktaba ya ulinganishaji wa ongezeko usiolingana na wakati, sifa ya `cli` ya chaguo-msingi inaweza kuzimwa katika `Cargo.toml` (`default-features = false`).

## Matumizi

Sintaksi ya vigezo vya nafasi inafanana na zana za kawaida za kulinganisha maabara. Baada ya kuanzisha njia ya udhibiti mara ya kwanza kupitia SSH, kufungua njia na usafirishaji wa sambamba hukamilika kiotomatiki:

```bash
# Kutuma maabara ya ndani kwenda upande wa mbali
msync -avz ./src user@host:/srv/assets

# Kuangalia mapema mpango wa ongezeko na kuziweka nje faili za kumbukumbu na za muda
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Kuvuta kutoka upande wa mbali hadi maabara ya ndani
msync -avz user@host:/srv/assets ./dst
```

Katika hali ya muunganisho wa moja kwa moja, upande wa mbali husikiliza kwenye milango mingi ya UDP; kiwombi kinahitaji tu anwani moja ya kuingia, na katika hatua ya msalama hupanuka kiotomatiki hadi milango yote:

```bash
# Kusikiliza upande wa mbali; :0 hupewa mporo na mfumo na kumalizia kuwa thabiti kati ya vikao
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Kutuma, kuvuta au kulinganisha pande mbili
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Kuchunguza aina ya NAT ya kompyuta hii na anwani zinazowezekana za IPv4/IPv6 na mtandari wa juu
msync probe
msync probe --json
```

### Maktaba iliyojengewa ndani

```rust
//! Kiongozi wa kutumia `StandaloneSecretAuth`, `bind_listener`, `serve_conn` na `run_pull` ndani ya mzunguko mmoja wa `hio` kufanya ulinganishaji wa kuvuta wa mzunguko wa ndani.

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

## Usalama

Hali za UDP/TCP za muunganisho wa moja kwa moja lazima zitoewe siri ya pamoja (`--secret` au `--secret-file`); ikiwa haipo, hitilafu hutokea moja kwa moja na programu hujitoka bila kurudi kwenye thamani ya chaguo-msingi iliyojengewa ndani. `--insecure-dev-secret` inatumika kwa majaribio ya ndani tu. Ikiwa kuita maktaba halaulizwi `SyncConfig::session_key`, onyo hutozwa na siri ya maendeleo ya umma hutumiwa; mazingira ya uzalishaji lazima yatoe siri hiyo waziwazi.

Upande wa data hutumia siri ya kikao kuzalisha AES-256-GCM yenye ufichuzu wa kuelekea kila upande, ukaguzi wa kila pakiti na ulinzi dhidi ya upyaushaji; fremu za udhibiti zilizobadilishwa au kuzushiwa zikatazwa wakati wa ufichuzi. Siri hufichwa katika toleo la `Debug` na kufutwa kabisa zinapoteuliwa.

Ufafanuzi wa njia ya kuhifadhi faili hutumia descripta ya faili ya maabara mizizi ya ulinganishaji kama kiango: Linux hupendelea `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, huku Unix nyingine zikidhibiti hatua kwa hatua kwa `O_NOFOLLOW`, kuzuia kutorokea kwa viungo vya kiishara. Bado kuna nafasi ya kubadilishwa kwa wakati mmoja kati ya uthibitishaji na kufungua njia baadaye; ili kuondoa kabisa TOCTOU, usomaji na uandikaji wa kuhifadhi lazima ubadilishwe kuwa shughuli zote za jamaa za fd, jambo ambalo linawekeza marekebisho ya baadaye.

## Kumbukumbu ya hali

`.msync/` iliyomo chini ya maabara mizizi ya ulinganishaji huhifadhi orodha za vipande na msingi wa ulinganishaji, ili kuruka faili zisizobadilika. Faili za hali zina mwisho wa ukaguzi wa baiti 16; baada ya kuandikwa, hulinganishwa na kuhifadhiwa kwenye diski, kisha maabara ya baba hajasifiwa. Kumbukumbu zilizoharibika au kukatizwa kutokana na kukosa umeme huzinduliwa wakati wa kupakia na kujengwa upya kama ulinganishaji wa kwanza.

Kikao kimoja tu cha uandishi kinaruhusiwa katika maabara yale wakati mmoja: `.msync/state.lock` hutekwa kwa kutumia `File::try_lock`, na mwandishi wa pili hupata hitilafu moja kwa moja. Hali ya mazoezi haizuii maabara hayo.

## Vigezo

### Vigezo vya jumla

- `-a`, `--archive`: mipangilio ya awali ya ulinganishaji wa hifadhi, alama ya hali ya uendeshanaji na kuwezesha ukaguzi wa kirekejea wa maabara.
- `-r`, `--recursive`: kukagua maabara kwa kirekejea (imeowekwa chaguo-msingi).
- `-z`: kuwezesha mipangilio ya awali ya ukandamizaji wa usafirishaji wa `zstd`.
- `-v`, `--verbose`: kuonyesha maelezo ya takwimu za usafirishaji.
- `-q`, `--quiet`: kuzuia toleo lote lisiyo la hitilafu.
- `-P`, `--progress`: kuonyesha telemetry ya maendeleo ya usafirishaji.
- `-n`, `--dry-run`: kufanya mazoezi ya mpango wa ulinganishaji bila kuandika au kufuta faili kwenye diski.
- `--stall-timeout <SECS>`: kukomesha ikiwa hakuna baiti za ongezeko zinazofika au uandikaji kwenye diski hukwama kwa sekunde zilizowekwa (chaguo-msingi `60`; `0` huzizuia).
- `--exclude <PATTERN>`: kuweka nje njia kwa mujibu wa kiolezo cha viambishi; inaweza kutajwa mara kadhaa.
- `--subdir <PATH>`: kuweka kikomo cha ulinganishaji kwenye maabara madogo yanayohusiana.
- `--no-gitignore`: kutoisoma `.gitignore`.
- `--ignore-file <PATH>`: kutaja faili ya desturi ya kanuni za kuziweka nje.
- `--delete`: kusafirisha shughuli za kufuta hadi upande mwingine.
- `--conflict <POLICY>`: sera ya kutatua migongano; chaguo ni `newest` (chaguo-msingi) au `keep-both`.
- `--watch`: kusikiliza mabadiliko ya mfumo wa faili kwa mfululizo na kufanya ulinganishaji wa ongezeko.

### Usafirishaji na muunganisho

- `-p`, `--ssh-port <PORT>`: kuziba mporo wa muunganisho wa SSH.
- `-i`, `--identity <KEY_PATH>`: kutaja ufunguo binafsi wa SSH; inaweza kutajwa mara kadhaa.
- `--remote-bin <BIN>`: njia ya `msync` inayotekelezwa upande wa mbali; chaguo-msingi ni `msync`.
- `--strict-host-key <POLICY>`: sera ya ufunguo wa host wa SSH; chaguo ni `accept-new` (chaguo-msingi), `strict` au `insecure`.
- `--tcp-only`: kuruka kufungua njia za UDP na kupitia usawazishaji wa SSH kuwezesha [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ya kuunganisha TCP kwa njia nyingi.
- `--ports <N>`: idadi ya milango ya UDP inayotumika kwa wakati mmoja katika uunganisho, masafa `1..=8`; chaguo-msingi ni `4`.
- `--tcp-conns <N>`: idadi ya viungo vya TCP vinavyotumika kwa wakati mmoja wakati wa kurudi kwenye TCP au chini ya `--tcp-only`, masafa `1..=6`; chaguo-msingi ni `3`, na vinashiriki mporo mmoja wa kusikiliza uliochaguliwa kwa nasibu.
- `--workers <N>`: idadi ya nyuzi za kukokotoa; `0` huiacha iwekezwe kiotomatiki.
- `--no-pin`: kuzima uendeshaji wa nyuzi kwenye kiini maalumu cha CPU.
- `--cc <MODE>`: hali ya udhibiti wa msongamano, chaguo ni `highspeed` (chaguo-msingi), `smooth`, `balanced`.
- `--compress <LEVEL>`: kiwango cha `zstd`, chaguo ni `auto` (chaguo-msingi), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Uthibitishaji na Utoaji

- `--secret <TEXT>`: siri ya pamoja kwa hali ya muunganisho wa moja kwa moja.
- `--secret-ro`: uthibitishaji kwa idhini ya kusoma tu.
- `--secret-file <PATH>`: kusoma siri ya pamoja kutoka kwenye faili.
- `--insecure-dev-secret`: kuruhusu siri ya ndani ya maendeleo, kwa ajili ya majaribio ya ndani tu.
- `--json`: kutoa data ya telemetria ya uhamisho kwa JSON.
- `-V`, `--version`: kuonyesha taarifa za toleo.

### Amri Ndogo

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: kusikiliza kwenye direktori; `--once` ni sawa na `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: kutuma direktori au faili moja.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: kuleta kwenye direktori ya ndani.
- `sync <LOCAL_DIR> <PEER>`: usawazishaji wa pande zote mbili.
- `probe`: kutoa taarifa za NAT na kiolesura cha kifaa hiki, inaweza kutumiwa pamoja na `--json`.

## Maelezo ya Tathmini ya Utendaji

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Kipimo kidogo cha Criterion kwa kifaa kimoja (macOS arm64): mzigo mseto wa 64 MiB katika mpito mmoja wa FastCDC + BLAKE3 ni takribani 966 MiB/s; kuingiza fahirisi tambarare 100,000 kunachukua takribani 21.1 ms (4.7 M kwa sekunde).

${ ./bench/detail.md }
