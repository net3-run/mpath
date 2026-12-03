# Terfynnydd gwek gwan croesthwyll llwydau lluosog

Mae `bbb` yn derfynnydd rhyngweithiol gwek gwan croesthwyll ac yn offer gweithredu gorchymyn un llinell. Mae'n defnyddio [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) i gwblhau codiad plân rheoli SSH ac yn codi sesiynau pell yn awtomatig, trwy [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) mae'n ceisio pedwar llwydd UDP (IPv4 / IPv6 rhyngrwyd cyhoeddus, rhyngrwyd gorchwyl a LAN) a chydgymeriad TCP gyffredin ar yr un pryd, gyda [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) yn darparu cynsawiad cyflwr, pasiant arddull gludynn a rhagweld allweddol leol.

Mae pob sesiwn yn rhannu pool porthau'r un proses cefndir. Ar ôl newid rhwng Wi-Fi a rhyngrwyd cebol neu doradwaith dymorol, mae'n ail-basio twc yn awtomatig ac yn adfer y sesiwn wreiddiol, heb rhaid gadael y terfynnydd pell neu ail-lwyth `tmux`.

## Cymhariaeth perfformiad

${ ./bench/overview.md }

## Gosod

Gweithredu `bbb` ar y ddau ben ar yr un pryd. Gellir ei adeiladu yn y pyncynhwys hwn a'i ddosbarthu yn ôl `~/.config/action`, neu ei gympilennol lleol yn uniongyrchol:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Defnyddio

Mae gramwer mewngofnodi rhyngweithiol a gorchymyn un llinell yn cyfateb â `ssh`; prysorir TTY a gorchymyn pell, caiff PTY ei ddyrrannu neu ei chael drosodd yn awtomatig yn ôl cydedfyrdd SSH.

```bash
# Mewngofnodi mewn modd rhyngweithiol i derfynnydd pell
bbb user@host

# Gweithredu gorchymyn un llinell pell (heb dyrrannu PTY)
bbb user@host ls -la

# Gorfod dyrrannu PTY i gyrraedd rhaglen bell rhyngweithiol
bbb -t user@host tmux attach

# Cysylltu'n uniongyrchol â phorth proses cefndir a UUID sesiwn hysbys heb drwy SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Ailgychwyn proses cefndir pell (gwirwediad ar ôl cydwyddo bbb pell)
bbb --restart user@host

# Ailgychwyn proses cefndir lleol yn unig
bbb --restart

# Golygu proses, cysylltiadau a sefyllgaredd pasio twc bbb lleol
bbb --status

# Golygu sefyllgaredd gweinydd pell ar yr un pryd (tynnu sŵn trwy SSH)
bbb --status user@host

# Allbwn darllenadwy i fecanwaith
bbb --status --json
```

Pan fo codiad y cleifiant a `bbb` pell yn anghyson, rhoddir gwall anghydfuddwch fersiwn yn union yn y cam codio, heb wanhau'n tawdd. Ar ôl cydwyddo binaries y ddau ben, defnyddiwch `bbb --restart user@host` i wneud i'r proses cefndir bell ddefnyddio'r binareidd newydd; bydd ailgychwyn yn gorffen y sesiynau sydd ar waith ar y proses cefndir hwnnw.

### Parametrau llinell gorchymyn

- `-t`, `--tty`: Gorfod dyrrannu terfynnydd gosod hyd yn oed prysorir gorchymyn pell.
- `-T`, `--no-tty`: Analluogi dyrrannu terfynnydd gosod, ni ellir defnyddio gyda `-t`.
- `-p`, `--port <PORT>`: Gorwysgadu porth SSH pell.
- `-i`, `--identity <PATH>`: Pennu llwybr allwedd breifat SSH.
- `--ssh-host-key <POLICY>`: Stratega allwedd gweinydd SSH, opsiynau: `strict`, `accept-new` (rhagosbariedig), `no`.
- `--remote-bin <BIN>`: Enw ffeil gweithredadwy `bbb` a godir trwy SSH ar y pen pell, rhagosbariedig `bbb`.
- `--predict <MODE>`: Rhagweld adlew leol, opsiynau: `always` (rhagosbariedig), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Nifer porthau UDP sy'n cael eu cysylltu'n gyforesynnol ar gyfer pob teulu cyfeiriad, ystod `1..=8`, rhagosbariedig `4`.
- `--tcp-only`: Analluogi pasio twc UDP, defnyddio llwydd TCP gyffredin yn uniongyrchol.
- `--timeout <SEC>`: Eiliadau cyn ailgymeru PTY sesiwn pell ar ôl dim cysylltiad calon a dim cysylltiad datgysyllt, rhagosbariedig `86400`, `0` ddim ailgymeru.
- `--daemon-idle <SEC>`: Eiliadau cyn i'r proses cefndir gadw ac dileu'r sŵc ar ôl i nifer y sesiynau ddisoddi i sero, rhagosbariedig `60`, `0` parhau'n barhaol.
- `--sock <PATH>`: Gorwysgadu llwybr sŵc Unix proses cefndir lefel defnyddiwr lleol.
- `--restart`: Ailgychwyn proses cefndir lefel defnyddiwr; gyda `[user@]host`, ailgychwyn y gweinydd hwnnw trwy SSH; heb, ailgychwyn y peiriant lleol.
- `--direct <ADDR>`: Cysylltu'n uniongyrchol â phwyntiau terfyn UDP/TCP proses cefndir ar waith, heb drwy SSH.
- `--uuid <HEX>`: Allwedd sesiwn dechdegol 32 bit i ddefnyddio gyda `--direct`.
- `--status`: Allbwn sefyllgaredd proses cefndir a sesiynau lleol; gyda `[user@]host`, allbwn sefyllgaredd pell ynghyd.
- `--json`: Allbwn canlyniaeth `--status` neu `--ls` mewn JSON.
- `--daemon`: Lansiadu'n glir yn fodd proses cefndir porth cyffredin.
- `--serve-session`: Gweithredu codiad ffrâm `MPCTL1` trwy fewnosod a allbwn safonol, gadael sesiwn unwaith i proses cefndir lefel defnyddiwr.
- `--ls`: Rhestru sesiynau byw mewn proses cefndir lefel defnyddiwr lleol.
- `--attach <ID>`: Ail-gysylltu PTY sesiwn byw lleol, a chynsawiad sgrin lawn o ffrâm 0; mewn TTY, gellir defnyddio `Ctrl-^ d` i gadw sesiwn pell a gollwng, `Ctrl-^ .` i dorri.
- `--kill <ID>`: Gorffen sesiwn byw gyda'r ID dechdegol 32 bit penodol.

### Gweld sefyllgaredd

Mae `bbb --status` yn darlludio sŵn fersiynol a ysgrifennir gan bob proses i'r cyfeiriad gweithredu, rhagosbariedig `<socket 目录>/bbb-stat/<pid>.stat`, adnewyddu bob eiliad, glanhau ar ôl i'r proses gadw neu goll cysylltiad am 30 eiliad. Felly:

- Nid oes neges IPC newydd rhwng `--status` a'r proses cefndir, felly nid oes cysylltiad fersiwn cod;
- Gellir darlludio sefyllgaredd cyn i'r proses cefndir fod mewn cyflwr marw neu'r rhyngrwyd adfer;
- Mae terfyn sefydlog ar faint y sŵn, uchafswm 32 cofnodoedd ym mlân llwybr, heb ehangu'n linell â nifer y llwybrau.

Mae'r allbwn wedi'i rannu'n dair adran: `daemon` yn rhestru porthau gwrando, nifer y sesiynau a stratega gadael wag; `client` yn rhestru'r pen arall, hyd y sesiwn, cam, rtt/colled datgysyllt, derbyn a anfon gyfanswm a nifer y llwybrau; `paths` yn rhestru math llan, sefyllgaredd, rtt, colled datgysyllt, ffenestr, ar y ffordd, derbyn a anfon gyfanswm a chyfeiriadau lleol/pell. Mewn terfynnydd, mae'n lliwio yn ôl sefyllgaredd; mewn terfynnydd na `--json`, mae'n allbwn testun pur neu JSON.

### Adfer gwek gwan

Mae adfer rhagosbariedig yn agored, heb rhaid ei gosod. Os yw'r cleifiant yn dawdd am 600 ms, caiff ei ymarferu fel goll cysylltiad, adfer yn y dilyniant canlynol:

1. Defnyddio cyfeiriad ymgyrch mwyaf diweddar gwybyddus i ail-basio twc (UDP, budged 2.5 eiliad);
2. Cysylltu'n uniongyrchol â phorth TCP cyffredin y pen arall ar yr un pryd, yr ail llwyddiannus sy'n ennill;
3. Os yw'r ddau'n methu, ail-codiod trwy SSH: codi `--serve-session` pell, newid eu cofnodau pasio twc diweddaraf, pasio twc gennych i gyfeiriad newydd y cleifiant, a chyffang'r llwybr newydd yn hot i'r un sesiwn mpath (nid yw'r uuid yn newid, mae PTY pell a chyflwr llif yn parhau).

Sylfaen ymarferu goll cysylltiad yw'r negeseuon a dderbynnir gan y cleifiant. I osgoi ymarferu sesiynau wag yn anghywir, mae'r proses cefndir yn anfon cysond cyflwr (PTY) neu gysylltiad calon 2 fet (exec) bob eiliad prysorir wag, ac yn ymateb ar unwaith i bob cysylltiad calon y cleifiant; dim ond prysorir dawdd ddwyfrydol sy'n myned adfer. Mae cam 3 yn dibynnu ar SSH fel TCP allforol arferol i ail-gynghori cyfeiriadau ymgyrch, mae `CreateSession` y gweinydd ar yr un uuid yn bwerfrol, pasio twc yn unig, heb ail-greu sesiwn. Budged gyfanswm adfer unwaith 60 eiliad, ar fethiant adgysylltu yn ôl 2/3/5/8/10 eiliad.

Pan fo sesiwn y gweinydd wedi gollwng (er enghraifft, `--timeout` pell wedi dod i ben neu ailgychwyn proses cefndir), bydd ail-godiad yn creu sesiwn newydd, nid yw `conv_id` y llwybr hen yn cyfateb mwyach, mae adfer yn methu; yn y bryd hwnnw, defnyddiwch `bbb --restart user@host` i lanhau a chysylltu eto.

Togyfannau diagnosis (peidiwch â'u gosod mewn defnydd arferol): `BBB_ROAM_TEST_SEC=<eiliad>` gorfod un adfer pan fydd y sesiwn yn cyrraedd yr eiliad hwnnw; `BBB_ROAM_TEST_SSH_ONLY=1` sipeidio'r ddau gam cyntaf, defnyddio SSH yn unig i ail-codi.

### Proses cefndir a diogelwch

- Ar ôl normalio cyfeiriad y sŵc, gwerthfawrogi perchnogaeth a hawdd `0700`, mae'r sŵc ei hun yn `0600`.
- Cyn y cysyllt cyntaf, costwng cleifiant arall UID yn ôl `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Mae'r proses cefndir yn derbyn dim ond sŵc hen sy'n cyfateb yn union â `--sock` llinell gorchymyn a'i llwybr ei hun, a lle mae'r pen arall wedi gadael neu heb ymateb.
- Mae Linux yn defnyddio `pidfd_open` + `pidfd_send_signal`, mewn Uniws eraill mae ail-derbyn cyd-destun yn y cefndir, diddymu TOCTOU a achosir gan ailddefnyddio PID.
- Mae mewnosod PTY, stdin exec (Unix) a chymorth allbwn proses cefndir wedi'u gosod ag uchafswm gwasgedd gwrth 4 MiB, i osgoi blocio neu ddadlifo'r peiriant cyfan.

## Manylebau profi perfformiad

${ ./bench/detail.md }
