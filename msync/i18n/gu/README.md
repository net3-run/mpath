# બહુ-માર્ગી વધારાત્મક ફાઇલ સિંક્રનાઇઝેશન

`msync` એ ઊંચી વિલંબતા, યાદૃચ્છિક પૅકેટ-હાનિ અને ક્રોસ-નેટવર્ક ડિરેક્ટરી વિતરણ માટેનું વધારાત્મક સિંક્રનાઇઝેશન કમાન્ડ-લાઇન ટૂલ છે, તેને એમ્બેડેડ લાઇબ્રેરી તરીકે પણ ઉપયોગમાં લઈ શકાય છે.

તે [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) દ્વારા કંટ્રોલ ચેનલ સ્થાપિત કરે છે અને રિમોટ પર સ્વચાલિત રીતે રિસીવર શરૂ કરે છે; ડ્યુઅલ-સ્ટૅક પબ્લિક નેટવર્ક અને ઓવરલે નેટવર્કના ચાર ચેનલો દ્વારા સમકાલીન પીયરિંગ-ટ્રાન્સફર કરે છે; પીયરિંગ નિષ્ફળ જાય તો [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) મલ્ટિ-પાથ TCP એગ્રિગેશન પર પાછું ફેરે છે અને DPLPMTUD દ્વારા પાથ MTUનું અનુકૂલનશીલ પરીક્ષણ કરે છે.

ડેટા પ્લેનમાં FastCDC કન્ટેન્ટ-બ્લોકિંગ, રેન્જ-સમરી તુલના, ઝીરો RTT વધારાત્મક ડાયરેક્ટ પુશ અને ઝીરો-કૉપી `Bytes` ફ્રેમ સ્ટ્રીમનો ઉપયોગ થાય છે; વાસ્તવિક લાઇન-સ્પીડ અનુસાર `zstd` ટ્રાન્સપેરન્ટ કમ્પ્રેશન અનુકૂલિત છે. ડિરેક્ટરી ઇન્ડેક્સ ફ્લેટ સોર્ટેડ ટેબલ અને પ્રીફિક્સ સમરી છે; મોટી ફાઇલોનું બ્લોકિંગ, BLAKE3 રૂટ હેશ અને બ્લોક સમરી બધું જ ડિસ્કના એક જ વાંચન પાસમાં પૂર્ણ થાય છે.

## પ્રદર્શન તુલના

${ ./bench/overview.md }

## ઇન્સ્ટોલેશન

ક્લાઇન્ટ અને રિમોટ રિસીવર બંને પર `msync` ઇન્સ્ટોલ કરવું જરૂરી છે. રિમોટ પર ઇન્સ્ટોલેશન ન હોય તો કમાન્ડ-લાઇન એક્ઝિટ કોડ `127` અને ઇન્સ્ટોલેશન સૂચના પાછી આપે છે:

```bash
cargo install msync
```

માત્ર એસિંક્રોનસ વધારાત્મક સિંક્રનાઇઝેશન લાઇબ્રેરી તરીકે એકીકૃત કરવામાં આવે તો, `Cargo.toml`માં ડિફૉલ્ટ `cli` ફીચર બંધ કરી શકાય છે (`default-features = false`).

## ઉપયોગ

પોઝિશનલ પેરામીટરની સિન્ટેક્સ સામાન્ય ડિરેક્ટરી સિંક્રનાઇઝેશન ટૂલ્સ જેવી જ છે. પ્રથમ વાર SSH દ્વારા કંટ્રોલ ચેનલ સ્થાપિત થયા પછી, પીયરિંગ અને સમકાલીન ટ્રાન્સફર સ્વચાલિત રીતે પૂર્ણ થાય છે:

```bash
# સ્થાનિક ડિરેક્ટરીને રિમોટ પર પુશ કરો
msync -avz ./src user@host:/srv/assets

# વધારાત્મક યોજનાની સમીક્ષા કરો અને લૉગ તથા તાત્કાલિક ફાઇલો બાકાત રાખો
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# રિમોટમાંથી સ્થાનિક ડિરેક્ટરીમાં પુલ કરો
msync -avz user@host:/srv/assets ./dst
```

ડાયરેક્ટ-કનેક્શન મોડ રિમોટ પર અનેક-પોર્ટ UDP લિસન કરે છે; ક્લાઇન્ટને માત્ર એક એન્ટ્રી એડ્રેસ આપવો પડે છે, હેન્ડશેક તબક્કે તે સ્વચાલિત રીતે તમામ પોર્ટ્સ સુધી વિસ્તરે છે:

```bash
# રિમોટ લિસનિંગ; :0 સિસ્ટમ દ્વારા પોર્ટ ફાળવવામાં આવે છે અને સેશનો વચ્ચે સ્થિર રાખવામાં આવે છે
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# પુશ, પુલ અથવા દ્વિદિશાત્મક સિંક્રનાઇઝેશન
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# સ્થાનિક NAT પ્રકાર અને ડ્યુઅલ-સ્ટૅક/ઓવરલે-નેટવર્ક ઉમેદવાર એડ્રેસનું પરીક્ષણ કરો
msync probe
msync probe --json
```

### એમ્બેડેડ લાઇબ્રેરી

```rust
//! એકલ-થ્રેડ `hio` રનટાઇમમાં `StandaloneSecretAuth`, `bind_listener`, `serve_conn` અને `run_pull`નો ઉપયોગ કરીને સ્થાનિક લૂપબૅક પુલ સિંક્રનાઇઝેશનનું દર્શાવણ.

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

## સુરક્ષા

ડાયરેક્ટ UDP/TCP મોડ માટે શેર્ડ સીક્રેટ પૂરો પાડવો ફરજિયાત છે (`--secret` અથવા `--secret-file`); ગેરહાજર હોય તો તરત ત્રુટિ સાથે એક્ઝિટ થાય છે અને બિલ્ટ-ઇન ડિફૉલ્ટ મૂલ્ય પર પાછું ફરતું નથી. માત્ર સ્થાનિક પરીક્ષણ માટે `--insecure-dev-secret`નો ઉપયોગ કરી શકાય છે. લાઇબ્રેરી કૉલમાં `SyncConfig::session_key` સેટ ન કરવામાં આવે તો ચેતવણી આપવામાં આવે છે અને જાહેર ડેવલપમેન્ટ સીક્રેટનો ઉપયોગ થાય છે; ઉત્પાદન વાતાવરણમાં તેને સ્પષ્ટપણે પસાર કરવું જરૂરી છે.

ડેટા પ્લેન સેશન કીમાંથી દિશાત્મક AES-256-GCM એન્ક્રિપ્શન તૈયાર કરે છે, દરેક પૅકેટનું સત્યાપન અને રિપ્લે સુરક્ષા પૂરી પાડે છે; છેડછાડ કરાયેલા અથવા નકલી કંટ્રોલ ફ્રેમ્સ ડિક્રિપ્શન તબક્કામાં જ નકારી કાઢવામાં આવે છે. `Debug` આઉટપુટમાં કીઓ સંવેદનશીલ ડેટાથી મુક્ત કરવામાં આવે છે અને મુક્તિની વેળાએ શૂન્ય કરવામાં આવે છે.

ડિસ્ક પર લખવાના પાથનું રિઝોલ્યુશન સિંક્રનાઇઝેશન રૂટ ડિરેક્ટરીના ફાઇલ ડિસ્ક્રિપ્ટરને એંકર તરીકે ઉપયોગમાં લે છે: Linux પ્રાથમિકતાથી `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`નો ઉપયોગ કરે છે, બાકીની Unix સિસ્ટમો તબક્કાવાર `O_NOFOLLOW` ચેક કરે છે, જેથી સિમ્બોલિક લિંક દ્વારા પાથ-એસ્કેપ રોકાય. ચેક અને ત્યારબાદ પાથ પ્રમાણે ફાઇલ ખોલવા વચ્ચે હજી સમકાલીન સ્થાનપરિવર્તનની સંભાવના રહે છે; TOCTOU સંપૂર્ણપણે દૂર કરવા માટે ડિસ્ક રાઇટ-રીડને સંપૂર્ણ fd-રિલેટિવ ઓપરેશન્સમાં બદલવું જરૂરી છે, જે ભાવિ સુધારાનો ભાગ છે.

## સ્ટેટસ કૅશ

સિંક્રનાઇઝેશન રૂટ ડિરેક્ટરીની અંદરની `.msync/` ફોલ્ડર બ્લોક ઇન્ડેક્સ અને સિંક્રનાઇઝેશન બેઝલાઇન સાચવે છે, જેથી ન બદલાયેલી ફાઇલોને સ્કિપ કરી શકાય. સ્ટેટસ ફાઇલના અંતે 16-બાઇટ ચેકસમ હોય છે; લખાણ પછી તેને સિંક્રનાઇઝ કરી ડિસ્ક પર ફ્લશ કરવામાં આવે છે અને પેરેન્ટ ડિરેક્ટરી અપડેટ થાય છે; વિદ્યુત-વિચ્છેદ અથવા ટ્રંકેશનને કારણે કૅશ બગડે તો લોડિંગ વખતે તે ત્યજી દેવામાં આવે છે અને પ્રથમ સિંક્રનાઇઝેશન પ્રમાણે ફરી બનાવવામાં આવે છે.

એક જ ડિરેક્ટરીમાં એક સમયે માત્ર એક રાઇટ સેશનને અનુમતિ છે: `.msync/state.lock` `File::try_lock` દ્વારા પ્રથમ જ કબજે કરવામાં આવે છે, બીજો રાઇટર તરત ત્રુટિ પામે છે. ડ્રાઇ-રન મોડમાં આ ડિરેક્ટરી બનાવવામાં આવતી નથી.

## પેરામીટર્સ

### સામાન્ય પેરામીટર્સ

- `-a`, `--archive`: આર્કાઇવ સિંક્રનાઇઝેશન પ્રીસેટ, સુસંગતતા-મોડ માર્કર, ડિરેક્ટરી રિકર્સિવ સક્રિય કરે છે.
- `-r`, `--recursive`: ડિરેક્ટરીને રિકર્સિવ રીતે સ્કેન કરો (ડિફૉલ્ટ રીતે સક્રિય).
- `-z`: `zstd` ટ્રાન્સફર કમ્પ્રેશન પ્રીસેટ સક્રિય કરો.
- `-v`, `--verbose`: ટ્રાન્સફર સ્ટેટિસ્ટિક્સની વિગતો આઉટપુટ કરો.
- `-q`, `--quiet`: ત્રુટિ સિવાયનો આઉટપુટ દબાવો.
- `-P`, `--progress`: ટ્રાન્સફર પ્રગતિનું ટેલિમેટ્રી આઉટપુટ કરો.
- `-n`, `--dry-run`: સિંક્રનાઇઝેશન યોજનાનું ડ્રાઇ-રન કરો; ડિસ્ક પર કોઈ ફાઇલ લખવામાં અથવા ડિલીટ કરવામાં આવતી નથી.
- `--stall-timeout <SECS>`: નિર્ધારિત સેકન્ડ સુધી કોઈ વધારાત્મક બાઇટ્સ મળે નહીં અથવા ડિસ્ક-રાઇટ થાય નહીં તો ટ્રાન્સફર રદ કરો (ડિફૉલ્ટ `60`, `0` અક્ષમ કરે છે).
- `--exclude <PATTERN>`: વાઇલ્ડકાર્ડ પેટર્ન પ્રમાણે પાથ્સ બાકાત રાખો; વારંવાર નિર્દિષ્ટ કરી શકાય છે.
- `--subdir <PATH>`: સિંક્રનાઇઝેશન પરિસરને સાપેક્ષ સબ-ડિરેક્ટરી સુધી મર્યાદિત કરો.
- `--no-gitignore`: `.gitignore` વાંચશો નહીં.
- `--ignore-file <PATH>`: કસ્ટમ ઇગ્નોર નિયમોની ફાઇલ નિર્દિષ્ટ કરો.
- `--delete`: વિરુદ્ધ પક્ષે ડિલીટ ઓપરેશન સિંક કરો.
- `--conflict <POLICY>`: સંઘર્ષ નિર્ણય નીતિ; વિકલ્પો `newest` (ડિફૉલ્ટ) અથવા `keep-both`.
- `--watch`: ફાઇલ સિસ્ટમ ફેરફારો સતત લિસન કરો અને વધારાત્મક રીતે સિંક કરો.

### ટ્રાન્સફર અને કનેક્શન

- `-p`, `--ssh-port <PORT>`: SSH કનેક્શન પોર્ટ ઓવરરાઇટ કરો.
- `-i`, `--identity <KEY_PATH>`: SSH પ્રાઇવેટ કી નિર્દિષ્ટ કરો; વારંવાર નિર્દિષ્ટ કરી શકાય છે.
- `--remote-bin <BIN>`: રિમોટ પર ચાલતો `msync` પાથ, ડિફૉલ્ટ `msync`.
- `--strict-host-key <POLICY>`: SSH હોસ્ટ-કી નીતિ; વિકલ્પો `accept-new` (ડિફૉલ્ટ), `strict`, `insecure`.
- `--tcp-only`: UDP પીયરિંગ સ્કિપ કરો અને SSH સંકલન દ્વારા [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) મલ્ટિ-પાથ TCP એગ્રિગેશન સક્રિય કરો.
- `--ports <N>`: એગ્રિગેટ થતા સમકાલીન UDP પોર્ટ્સની સંખ્યા, વ્યાપ `1..=8`, ડિફૉલ્ટ `4`.
- `--tcp-conns <N>`: TCP ફૉલબૅક અથવા `--tcp-only` હેઠળ સમકાલીન TCP કનેક્શનોની સંખ્યા, વ્યાપ `1..=6`, ડિફૉલ્ટ `3`, તમામ કનેક્શનો એક જ રેન્ડમ લિસનિંગ પોર્ટ શેર કરે છે.
- `--workers <N>`: કમ્પ્યુટિંગ થ્રેડ્સની સંખ્યા, `0` એ સ્વચાલિત ફાળવણી છે.
- `--no-pin`: CPU કોર-પિનિંગ અફિનિટી બંધ કરો.
- `--cc <MODE>`：કન્જેશન કંટ્રોલ મોડ, પસંદ કરવાના વિકલ્પો `highspeed` (ડિફૉલ્ટ), `smooth`, `balanced`.
- `--compress <LEVEL>`：`zstd` સ્તર, પસંદ કરવાના વિકલ્પો `auto` (ડિફૉલ્ટ), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### પ્રમાણીકરણ અને આઉટપુટ

- `--secret <TEXT>`：ડાયરેક્ટ કનેક્શન મોડ માટેની શેર કરેલી કી.
- `--secret-ro`：રીડ-ઓનલી અધિકારો સાથે પ્રમાણીકરણ.
- `--secret-file <PATH>`：ફાઇલમાંથી શેર કરેલી કી વાંચો.
- `--insecure-dev-secret`：અંતર્નિહિત ડેવલપમેન્ટ કીને અનુમતિ આપો; માત્ર લોકલ ટેસ્ટિંગ માટે.
- `--json`：ટ્રાન્સમિશન ટેલિમેટ્રી JSON સ્વરૂપમાં આઉટપુટ કરો.
- `-V`, `--version`：વર્ઝનની માહિતી દર્શાવો.

### સબકમાન્ડ

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：ડિરેક્ટરી લિસન કરો; `--once` એ `--max-sessions 1` જેટલું જ છે.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：ડિરેક્ટરી અથવા એક ફાઇલ પુશ કરો.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：લોકલ ડિરેક્ટરીમાં પુલ કરો.
- `sync <LOCAL_DIR> <PEER>`：બે-દિશાવારિ સિંક કરો.
- `probe`：લોકલ NAT અને ઇન્ટરફેસ પ્રોફાઇલ આઉટપુટ કરો; `--json` સાથે વાપરી શકાય.

## પ્રદર્શન મૂલ્યાંકનની વિગતો

${ ./bench/pairwise.md }

${ ./bench/local.md }

> સિંગલ-મશીન Criterion માઇક્રો-બેન્ચમાર્ક (macOS arm64)：64 MiB મિશ્ર લોડની એક પાસમાં FastCDC + BLAKE3 લગભગ 966 MiB/s; 100,000 ફ્લેટ ઇન્ડેક્સ પ્રવેશોમાં લગભગ 21.1 ms (4.7 M પ્રવેશો/s).

${ ./bench/detail.md }
