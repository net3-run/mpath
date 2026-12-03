# Termînala tora qels a pir rêyî ya pir platformî

`bbb` e termînala carbeza tora qels a pir platformî û amûra çalakkirina emirê xêza yek. E bi [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) ve rûyê kontrolê SSH-ê temam dike û bikoşerê seansên dûrê kişîne, bi [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) ve bi hevre hewildanê qandila UDP ya çar kanalan — IPv4 / IPv6 a tora giştî, tora over û LAN — û kombûna TCP ya hevbirrî, bi [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) ve sinxronîzasyona rewşê, derbasbûna şêweya kursor û pêşbînîya kîlîtan a herêmî peyda dike.

Hemû seans heman komê portên daemon-a paşxaneyê parve dikin. Piştî guhertina navbera Wi-Fi û tora şaneyî an qutbûna demkî ya torê, qandilê otomatîk ji nû ve dike û seansa berê vedigere, ne hewce ye ku ji termîna dûr derkevî an `tmux` ji nû ve barkirin.

## Berawirdkirina performansê

${ ./bench/overview.md }

## Sazkirin

Her du alî heman demê `bbb` bimeşînin. Dikare piştî avakirinê li vî repo bi gorî `~/.config/action` ve belavkirinê diyar bikin, an rasterast li cihê xwe bi kompîl bikin:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Bikaranîn

Sîntaksê çûyina carbez û emirê xêza yek wekî `ssh` e; dema TTY û emira dûrê hevdirevî bibin, li gorî konvansiyona SSH-ê otomatîk PTY-ê bide an derbas bike.

```bash
# Çûyina carbeza termîna dûrê
bbb user@host

# Çalakkirina emira xêza yek a dûrê (PTY nayê dayîn)
bbb user@host ls -la

# Zor PTY-ê bide û bimeşe nav bernameya carbeza dûrê
bbb -t user@host tmux attach

# Bê SSH, rasterast bi portê parêzvanê ya diyarkirî û UUID-ya seansê ve girêde
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Daemon-a dûrê ji nû ve bimeşîne (piştî bilindkirina bbb ya dûrê bimeşîne)
bbb --restart user@host

# Tenê daemon-a cihê xwe ji nû ve bimeşîne
bbb --restart

# Rewşa pêvajoya bbb ya cihê xwe, girêdan û qandilê bibîne
bbb --status

# Rewşa xozê dûrê jî bi hev bibîne (bi SSH ve carek ronahî bikişîne)
bbb --status user@host

# Derdana xwendbar ji aliyê makîneyê
bbb --status --json
```

Dema protokolê rêberî ya kiryar û `bbb` ya dûrê ne wek hev bin, di qonaxa rêberiyê de rasterast nehevbûna versiyonê tê ragihandin, bêdengî dûr naxiste. Piştî bilindkirina bînanerî yên her du alî, bi `bbb --restart user@host` ve daemon-a dûrê bide karanîna bînanerî nû; destpêkirina dubare seansên ku li ser wê daemon-ê dikeve kar rawestîne.

### Parametreyên emira rêzê

- `-t`, `--tty`: Her çend emira dûrê hate diyarkirin jî, zorê termîna nakokê bide.
- `-T`, `--no-tty`: Dayîna termîna nakokê bisekinîne, nikare bi `-t` re bê bikaranîn.
- `-p`, `--port <PORT>`: Portê SSH-ê yê dûrê biguherîne.
- `-i`, `--identity <PATH>`: Rêya anaşeya serkeftî ya SSH-ê diyar bike.
- `--ssh-host-key <POLICY>`: Polîtîka anaşeya xozê ya SSH-ê, hilbijêr `strict`, `accept-new` (ji destpêkê), `no`.
- `--remote-bin <BIN>`: Navê dosyayê çalakê `bbb` ku ji aliyê dûr ve bi SSH ve tê kişandin, ji destpêkê `bbb`.
- `--predict <MODE>`: Pêşbînîya paşvedana herêmî, hilbijêr `always` (ji destpêkê), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Hejmara portên UDP-ê yên ku bi hev girêdayî ne li her malbate navnan, rêjê `1..=8`, ji destpêkê `4`.
- `--tcp-only`: Qandila UDP bisekinîne, rasterast bi kanala TCP ya hevbirrî ve bimeşe.
- `--timeout <SEC>`: Hejmara çiryan piştî ku têkiliya dilê sifir û pakeya sifir qut bibe, ji bo vegerandina PTY ya seansa dûrê, ji destpêkê `86400`, `0` nagere.
- `--daemon-idle <SEC>`: Hejmara çiryan piştî ku hejmara seansan bigihêje sifir, daemon derkeve û socket-ê rake, ji destpêkê `60`, `0` dimîne.
- `--sock <PATH>`: Rêya Unix socket-ê ya daemon-a asta bikarhêner a herêmî biguherîne.
- `--restart`: Daemon-a asta bikarhêner ji nû ve bimeşîne; bi `[user@]host` ve wê xozê bi SSH ve ji nû ve bimeşîne, bê wê jî cihê xwe ji nû ve bimeşîne.
- `--direct <ADDR>`: Bê SSH, rasterast bi xala dawî ya UDP/TCP ya daemon-ê ya dikeve kar ve girêde.
- `--uuid <HEX>`: Anaşeya seansê ya 32 bîta hezdehî ya bi `--direct` re tê bikaranîn.
- `--status`: Rewşa daemon û seansên cihê xwe derxîne; bi `[user@]host` ve rewşa dûrê jî bi hev derxîne.
- `--json`: Encamê `--status` an `--ls` bi JSON-ê derxîne.
- `--daemon`: Rasterast bi moda daemon-a portên hevbirrî yên paşxaneyê ve dest pê bike.
- `--serve-session`: Bi navbera vekişîn/vedana standard, rêberiya çarçoveya `MPCTL1` bimeşîne, seansa yekane bide daemon-a asta bikarhêner.
- `--ls`: Seansên zindî yên di nav daemon-a asta bikarhêner a cihê xwe de lîste bike.
- `--attach <ID>`: Vegere PTY ya seansa zindî ya cihê xwe, û ji çarçoveya 0 de ekranê tevahî bi sinxron bide; di TTY-ê de dikare bi `Ctrl-^ d` ve seansa dûrê biparêze û veqete, bi `Ctrl-^ .` ve qut bike.
- `--kill <ID>`: Seansa zindî ya bi ID-ya 32 bîta hezdehî ya diyarkirî rawestîne.

### Dîtina rewşê

`bbb --status` ronahiya bi versiyonê ya ku her pêvajo di peldanka çalakiyê de nivîse dibixwîne, ji destpêkê `<socket 目录>/bbb-stat/<pid>.stat`, her çirye nûve dike, piştî derketina pêvajoyê an qutbûna têkilî ya 30 çiryan paqij dike. Lewma:

- Di navbera `--status` û daemon-ê de peyamek nû ya IPC-ê tune ye, ji ber vê yekê girêdana versiyona protokolê jî tune ye;
- Ronahî hîn jî dikare were xwendin, çetayî daemon-ê mirineke nehatî an vegerandina torê;
- Mezinahiya ronahiyê sînorek sabît heye, tabloya rêyan herî zêde 32 nûnek e, ne li gorî hejmara rêyan bi awayekî xêzikî fire dibe.

Derdan sê beşan dibe: `daemon` portên guhdarîker, hejmara seansan û polîtîka derketina valakî lîste dike; `client` aliyê din, dirêjahiya seansê, qonax, rtt/jibûna pakeyan, şandin û wergirtina tevahî û hejmara rêyan lîste dike; `paths` li gorî slot cureya lane, rewş, rtt, jibûna pakeyan, pencere, li ser rê, şandin û wergirtina tevahî û navnîşa cihê xwe/aliyê din lîste dike. Li termînalê li gorî rewşê reng dike, di ne-termînal an `--json` de nivîsa saf an JSON derdixe.

### Vegerandina tora qels

Vegerandin ji destpêkê ve vekirî ye, ne hewce ye sererastkirin. Dema kiryar 600 ms xumûş bimîne wek qutbûn tê diyarkirin, bi vê rêyê vedigere:

1. Bi navnîşa namzetê dawî yê diyarkirî qandila nû bike (UDP, budcêya 2.5 çiryan);
2. Bi hev rasterast bi portê TCP ya hevbirrî ya aliyê din ve girêde, yê pêşî serkeftî windê;
3. Dema herdu winda bibin, ji nû ve bi SSH ve rêberî bike: seansa dûrê `--serve-session` bikişîne, profîlên qandila dawî yên herdu alî bi hev bide, ji xizmetger ve bi navnîşa nû ya kiryarê qandila nû bike, û rêya nû germ bike nav heman seansa mpath (uuid neguhere, PTY û rewşa berdana dûrê tê parastin).

Bingeha diyarkirina qutbûnê peyama ku kiryar werdigire ye. Ji bo ku seansa valakî neyê şaşt kirin, daemon dema valakî her çirye carekê bi zor peyama sinxronîzasyona rewşê (PTY) an dilê 2 byte (exec) dişîne, û rastiye bersiva her dilê kiryarê dide; tenê dema rastînî bêdengiya du-alî girê dibe vegerandinê. Gava 3 bi vê xêza TCP ya derketina asayî ya SSH ve tê aramanîn, ji bo navnîşên namzetê ji nû ve diyalog bike, xizmetger ji bo `CreateSession` ya heman uuid-ê heman-bandor e, tenê qandila nû dike, seansê nû nîne. Budcêya tevahî ya vegerandinekê 60 çiryan e, piştî windabûnê bi dûrxistina 2/3/5/8/10 çiryan ji nû ve hewil dike.

Dema seansa xizmetger diheviyaye (mînak `--timeout` ya dûrê derbas bibe an daemon ji nû ve bimeşe), rêberiya nû seansa nû çêdike, `conv_id` ya rêya kevn diheviye, vegerandin winda dibe; di vê demê de bi `bbb --restart user@host` ve paqij kirin û ji nû ve girêdan.

Valvên pênaseyê (di bikaranîna asayî de ne diyar bikin): `BBB_ROAM_TEST_SEC=<çirye>` dema seans digihêje vê hejmara çiryan carekê bi zor vegerandinê bimeşîne; `BBB_ROAM_TEST_SSH_ONLY=1` du gavên pêşîn derbas bike, tenê bi SSH ve ji nû ve rêberî bike.

### Daemon û ewlekarî

- Piştî nûjenkirina peldanka socket-ê, xwedî û destûra `0700` tê kontrolkirin, socket-ê xwe `0600` e.
- Berî pakeya pêşîn, bi `SO_PEERCRED` (Linux) / `getpeereid` (macOS) ve kiryarên UID-ê din asteng dike.
- Daemon tenê socket-ên kevn digire ku di emira rêzê de `--sock` bi rêya wê ya xwe bi awayekî tam wekhev e û aliyê din derketiye an bersiv nedane.
- Linux bi `pidfd_open` + `pidfd_send_signal` ve, Unixên din di paşxaneyê de nasnameyê ji nû ve kontrol dike, TOCTOU-ya ji dubarebûna PID-ê vala dike.
- Vekişîna PTY, stdin ya exec (Unix) û rêza derdanê ya daemon-ê hemû sînorek paşberxwedanê ya 4 MiB tê danîn, ji bo ku rawestandin an ketana makîneya tevahî neyê.

## Detayên pênaseya performansê

${ ./bench/detail.md }
