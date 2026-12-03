# Transplatforma multivoja malfortreta terminalo

`bbb` estas transplatforma malfortreta interaktiva terminalo kaj unu-linia komandilo. Ĝi uzas [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) por la SSH-kontrolplanan starigon kaj aŭtomate lanĉas la foran sesion; per [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) ĝi samtempe provas kvar kanalojn — publikan IPv4, IPv6, superreton kaj LAN — por UDP-forpluado kaj dividatan TCP-agregadon. [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) provizas statan sinkronigon, kursorstilan travivon kaj lokalan klavapredikon.

Ĉiuj sesioj dividas la saman fona demona-proceza porta kolektaron. Post interŝanĝo inter Wi-Fi kaj celula reto aŭ momenta interretaperdo, aŭtomate re-forpluadiĝas kaj la originala sesio restarigas, sen la bezono forlasi la foran terminalon aŭ rekargi `tmux`.

## Presta komparado

${ ./bench/overview.md }

## Instalo

Simultane lanĉi `bbb` ambaŭ flanke. Post konstruado ĉi-repoze, oni povas disdoni laŭ la konfiguro en `~/.config/action`, aŭ rekompili loke:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Uzo

La sintakso por interaktiva ensalto kaj unu-linia komando kongruas kun `ssh`; ĉe TTY kaj fora komando, PTY estas aŭtomate asignata aŭ saltata laŭ SSH-konvencioj.

```bash
# Interaktiva ensalto al fora terminalo
bbb user@host

# Fora unu-linia komando (sen PTY-asignado)
bbb user@host ls -la

# Forca PTY-asignado por eniri foran interaktivan programon
bbb -t user@host tmux attach

# Rekta konekto al konata demona porto kaj sesia UUID, sen SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Restarto de la fora demona procezo (efektivigi post fora bbb-ĝisdatigo)
bbb --restart user@host

# Nur restarto de la loka demona procezo
bbb --restart

# Rigardo de la loka bbb-procezo, konektoj kaj forpluado-stato
bbb --status

# Simultana rigardo de la fora ĉefmaŝa stato (unu kopio ŝipata tra SSH)
bbb --status user@host

# Maŝine legebla eligo
bbb --status --json
```

Kiam la stariga protokolo inter la kliento kaj la fora `bbb` ne kongruas, ĝi rekte raportas versiomalkongruon dum la stariga fazo, sen silenta malaltigo. Post ĝisdatigo de la binaraj dosieroj ĉe ambaŭ flancoj, uzi `bbb --restart user@host` por fari la foran demonan procezon uzi la novan binaran dosieron; la restarto terminas la nun funkciantajn sesiojn sur tiu demona procezo.

### Komandiliniaj parametroj

- `-t`, `--tty`: Eĉ se fora komando estas indikita, forci pseudan terminalon (PTY).
- `-T`, `--no-tty`: Malebligi pseudan terminalon; ne kongruas kun `-t`.
- `-p`, `--port <PORT>`: Superi la foran SSH-porton.
- `-i`, `--identity <PATH>`: Indiki la vojon al la SSH-privata ŝlosilo.
- `--ssh-host-key <POLICY>`: SSH-ĉefmaŝa ŝlosila politiko; eblaj valoroj: `strict`, `accept-new` (defaŭlte), `no`.
- `--remote-bin <BIN>`: La ekzekvebla dosiernomo de `bbb` lanĉata tra SSH; defaŭlte `bbb`.
- `--predict <MODE>`: Loka ekraŭa prediko; eblaj valoroj: `always` (defaŭlte), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Nombro de samtempe ligitaj UDP-portoj por ĉiu adresfamilio; gamo `1..=8`, defaŭlte `4`.
- `--tcp-only`: Malebligi UDP-forpluadon; rekta uzi la dividatan TCP-kanaŭlon.
- `--timeout <SEC>`: Sekojn post nulaj batokuloj kaj nulaj paketoj, por rekupri la foran sesian PTY; defaŭlte `86400`, `0` ne rekupras.
- `--daemon-idle <SEC>`: Sekojn post kiam la sesienombro iĝas nulo, por ke la demona procezo eliru kaj forigu la soketojn; defaŭlte `60`, `0` daŭras nura.
- `--sock <PATH>`: Superi la lokan uzantnivelean demonan Unix-soketvojon.
- `--restart`: Restarti la uzantnivelean demonan procezon; kun `[user@]host`, restarti tiun maŝinon tra SSH; sen ĝi, restarti la lokalan.
- `--direct <ADDR>`: Sen SSH, rekta konekto al la UDP/TCP-fino de la funkcianta demona procezo.
- `--uuid <HEX>`: La 32-cifera heksadesuma sesa ŝlosilo, uzata kun `--direct`.
- `--status`: Eligi la lokan demonan kaj sesian staton; kun `[user@]host`, samtempe eligi la foran staton.
- `--json`: Eligi la `--status` aŭ `--ls` rezultojn kiel JSON.
- `--daemon`: Eksplike lanĉi en fona dividata-porta demona-proceza reĝimo.
- `--serve-session`: Per enigo/eligvo gvidi per `MPCTL1` kaŝoj kaj transdoni unuopa sesio al la uzantnivelea demona procezo.
- `--ls`: Listi la vivantajn sesiojn en la loka uzantnivelea demona procezo.
- `--attach <ID>`: Rekonekti al la PTY de la loka vivanta sesio kaj tuteblen sinkronigi la ekranon de kaŝo 0; en TTY, `Ctrl-^ d` tenas la foran sesion kaj diverĝas, `Ctrl-^ .` malkonektas.
- `--kill <ID>`: Fini la vivan sesion kun la indikita 32-cifera heksadesuma sesa ID.

### Stata rigardo

`bbb --status` legas versian statan kopion skribitan de ĉiu procezo en la ekzekuta direktorio, defaŭlte `<socket 目录>/bbb-stat/<pid>.stat`, ĝisdatigita ĉiusekude; post proceza eliro aŭ 30-sekunda malkonekteco, ĝi estas forigita. Do:

- inter `--status` kaj la demona procezo ne ekzistas novaj IPC-mesaĝoj, do ne ekzistas protokola versia ligeco;
- staton eblas legi eĉ kiam la demona procezo estas senkonscia aŭ antaŭ retneta reaktivigo;
- la kopia volumo havas fiksan maksimumon; la vojtabelo havas maksimume 32 enirojn kaj ne kreskas lineare kun la vojnombro.

La eligo havas tri sekciojn: `daemon` listas la laŭtaĝajn portojn, sesienombro kaj malaktiva eliro-strategio; `client` listas la kontraŭparton, sesian daŭron, fazon, rtt/perdoprocenton, kumulajn senditajn/ricevitajn kaj vojnombro; `paths` laŭslotas lanon tipojn, staton, rtt, perdoprocenton, fenestron, vojan, kumulajn senditajn/ricevitajn kaj la lokajn/kontraŭajn adresojn. Sub terminalo la statoj estas kolorigitaj; ekster terminalo aŭ per `--json` la eligo estas pura teksto aŭ JSON.

### Malfortreta restarigo

Restarigo estas defaŭlte ŝaltita, sen bezono de konfiguro. Kiam la kliento silentas dum 600 ms, ĝi konsideras ĝin malkonektita; restarigo sekvas tiun ordon:

1. Re-forpluado per la laste konata kandida adreso (UDP, 2,5-sekunda buĝeto);
2. Samtempe rekta konekto al la kontraŭa dividata TCP-porto; la unue sukcesa venkas;
3. Se ambaŭ malsukcesas, re-stari tra SSH: lanĉi la foran `--serve-session`, interŝangi la plej novajn forpluadajn profilojn de ambaŭ partoj, la servilo re-forpluadas al la nova klienta adreso kaj varma aldonas la novan ligon al la sama mpath-sesio (uuid ne ŝanĝiĝas, la fora PTY kaj fluoj konserviĝas).

La bazo por juĝi malkonektecon estas la mesaĝoj ricevataj de la kliento. Por eviti misjuĝi idle sesiojn, la demona procezo ĉiusekude fortas stati sinkronigon (PTY) aŭ 2-bajan batokulon (exec) dum malaktiviteco, kaj tuj respondas al ĉiu klienta batokulo; nur vere duobla silenteco enigas restarigon. La 3-a paŝo dependas de SSH kiel ordinaran foran TCP-kanalon por renegoci kandidajn adresojn; la servilo estas idempotenta por samuuid `CreateSession` — nur re-forpluado, ne sesia rekreo. Unuopa restariga totala buĝeto estas 60 sekundoj; post malsukceso, rekura provado kun malrapidiĝo de 2/3/5/8/10 sekundoj.

Kiam la servila sesio ne plu ekzistas (ekz., la fora `--timeout` alvenis aŭ la demona procezo restartis), re-starigo kreas novan sesion; la malnova ligan `conv_id` ne plu kongruas, do restarigo malsukcesas; tiam uzi `bbb --restart user@host` por purigi kaj rekonekti.

Diagnostikaj ŝaltiloj (ne uzi en normala uzo): `BBB_ROAM_TEST_SEC=<sek>` fortas unu restarigon ĉe tiu sekundo de la sesio; `BBB_ROAM_TEST_SSH_ONLY=1` saltas la unuajn du paŝojn kaj faras nur SSH re-starigon.

### Demona procezo kaj sekureco

- Post normigo de la soketdirektorio, verki la posedanton kaj `0700` permesojn; la soketo mem estas `0600`.
- Antaŭ la unua mesaĝo, per `SO_PEERCRED` (Linux) / `getpeereid` (macOS) bloki klientojn de malsama UID.
- La demona procezo nur prenas malnovajn soketojn kiuj kongruas eksakte la komandilinan `--sock` kaj la propran vojon, kaj kies kontraŭparto jam eliris aŭ ne respondas.
- Linux uzas `pidfd_open` + `pidfd_send_signal`; aliaj Unix-sistemoj re-verkas la identecon en fono, eliminante la PID-reuzan TOCTOU-risron.
- PTY-eno, exec enigo (Unix) kaj la demona-proceza eligkaŝo ĉiuj havas 4 MiB malantaŭprem-an maksimumon, por eviti blokon aŭ ĝeni la tutan sistemon.

## Presta testometaĵo

${ ./bench/detail.md }
