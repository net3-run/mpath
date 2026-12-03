# Multiplataformako sare-ahuleko bide anitzeko terminala

`bbb` da multiplataformako sare-ahuleko terminal interaktiboa eta lerro bakarretako aginduen exekuzio tresna. [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) bidez SSH kontrol-planoa hasi eta urruneko sesioak automatikoki abiarazten ditu; [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) bidez, Interneteko IPv4 / IPv6, gainjartze-sarea eta LANeko bide lau bidez UDP zulo-egitea eta TCP konpartitutako agregazioa saiatzen ditu; [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) bidez, aldiz, egoera sinkronizazioa, kursor-estiloaren igarotaera eta lokalkiko tekla aurreikuspena ematen ditu.

Sesio guztiak atzeko prozesu demonio baten portuen berde partekatzen dute. Wi-Fi eta zelular sareen artean aldaketak edo sare-ebaketa behin-behinekoak gertatzean, automatikoki berriro zuloa egin eta jatorrizko sesioa berrezarri egiten da, urruneko terminala ixteko edo `tmux` berrikargatzeko beharrik gabe.

## Prestazio-konparazioa

${ ./bench/overview.md }

## Instalatzea

Bi muturretan `bbb` aldi berean exekutu. Biltegirari honetan eraikitzen bada, `~/.config/action` bidez banatzea konfiguratu daiteke, edo zuzenean lokalki konpilatu:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Erabilera

Sarrera interaktiboaren eta lerro bakarretako aginduen sintaxia `ssh`-ena da; TTY eta urruneko agindiak aurkitzean, SSH akordioak jarraituz PTY automatikoki eskuratu edo saltzak.

```bash
# Urruneko terminalera sarrera interaktiboa
bbb user@host

# Urruneko lerro bakarretako agindua exekutatzea (PTY eskuratu gabe)
bbb user@host ls -la

# PTY zorrotz eskuratu urruneko programa interaktiboan sartzeko
bbb -t user@host tmux attach

# SSH bidea inguratu, ezagun den atzeko portua eta sesio UUID zuzenean konektatzeko
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Urruneko prozesu demonioa berrabiarazi (urruneko bbb bertsioa igotzean exekutu)
bbb --restart user@host

# Lokalkiko prozesu demonioa soilik berrabiarazi
bbb --restart

# Lokalkiko bbb prozesua, konexioak eta zulo-egitearen egoera ikusi
bbb --status

# Urruneko ostalariaren egoera aldi berean ikusi (SSH bidez irudi behin-behineko bat hartu)
bbb --status user@host

# Irteera makina-irakurgarria
bbb --status --json
```

Bezeroaren eta urruneko `bbb`-ren bootstrapping protokoloa desberdina bada, hasierako fasean zuzenean bertsio-desegokera jakinarazten da, isilki jaitsi gabe. Bi muturreko binarioak bertsioa igo ondoren, `bbb --restart user@host` erabiliz urruneko prozesu demonioa binario berria erabiltzera pasa; berrabiarazteak prozesu demonio horretan exekutatzen ari diren sesioak amaituko ditu.

### Komando lerroko argumentuak

- `-t`, `--tty`: urruneko aginda zehaztuta ere, zorrozki pseudo-terminala eskuratu.
- `-T`, `--no-tty`: pseudo-terminalaren eskuratzea desgaitu; `-t`-rekin batera ezin erabili.
- `-p`, `--port <PORT>`: urruneko SSH portua gainjartu.
- `-i`, `--identity <PATH>`: SSH gako pribatura bidea zehaztu.
- `--ssh-host-key <POLICY>`: SSH ostalariaren gakoen politika; aukerak: `strict`, `accept-new` (lehenetsia), `no`.
- `--remote-bin <BIN>`: urruneko SSH bidez abiarazten den `bbb` exekutzabe baten izena; lehenetsita: `bbb`.
- `--predict <MODE>`: lokalkiko irudiketa aurreikuspena; aukerak: `always` (lehenetsia), `adaptive`, `never`, `experimental`.
- `--ports <N>`: helbide-arau bakoitzeko elkarrekin lotzen diren UDP portuen kopurua; tartea: `1..=8`, lehenetsita: `4`.
- `--tcp-only`: UDP zulo-egitea desgaitu, TCP konpartitutako kanala zuzenean erabili.
- `--timeout <SEC>`: bihotz-tiketarik eta datu-paketarik jasota gero urruneko sesioaren PTY berreskuratzeko segunduak; lehenetsita: `86400`, `0` ez da berreskuratzen.
- `--daemon-idle <SEC>`: sesio-kopurua zero denean prozesu demonioa ixtea eta soketa ezabatzea den segunduak; lehenetsita: `60`, `0` etengabe mantenduko da.
- `--sock <PATH>`: lokalkiko erabiltzaile-mailako prozesu demonioaren Unix soka bidea gainjartu.
- `--restart`: erabiltzaile-mailako prozesu demonioa berrabiarazi; `[user@]host` badu, SSH bidez ostalari horrena berrabiarazi; ez badu, lokalkikoa berrabiarazi.
- `--direct <ADDR>`: SSH bidea inguratu, exekutatzen ari den prozesu demonioaren UDP/TCP muturra zuzenean konektatzeko.
- `--uuid <HEX>`: `--direct`-rekin batera erabiltzeko 32 bit-ko hamaseitar sesio-gakoa.
- `--status`: lokalkiko prozesu demonioaren eta sesioen egoera irteera; `[user@]host` badu, urruneko egoera ere irteera.
- `--json`: `--status` edo `--ls` emaitzak JSON formaturatuta irteera.
- `--daemon`: atzeko portu konpartitutako prozesu demonio moduan zuzenean abiarazi.
- `--serve-session`: sarrera/irteera estandardetik `MPCTL1` marken bootstrapping exekutu; sesio bakarra erabiltzaile-mailako prozesu demonioari eman.
- `--ls`: lokalkiko erabiltzaile-mailako prozesu demonioan bizirik dauden sesioak zerrendatu.
- `--attach <ID>`: lokalkiko bizirik dagoen sesioaren PTY-ri berriro konektatu, eta 0. markatik osoko pantailan irudia sinkronizatu; TTYn `Ctrl-^ d` erabiliz urruneko sesioa mantendu eta bereizi, `Ctrl-^ .`-kin deskonektatu.
- `--kill <ID>`: 32 bit-ko hamaseitar sesio ID zehaztu duen bizirik dagoen sesioa amaitu.

### Egoera ikuspegia

`bbb --status` prozesu bakoitzak exekuzio-karakterearen barruan idazten duen bertsiozko irudia irakurten da; lehenetsita: `<socket 目录>/bbb-stat/<pid>.stat>`, segundu bakoitzean berriztatzen da, prozesua irten edo 30 segundotan harremana galdu ondoren garbitzen da. Beraz:

- `--status` eta prozesu demonioaren artean IPC mezurik ez da gehitzen, beraz ez dago protokolo bertsio-lotura;
- prozesu demonioa hilda dagoen edo sareak berreskuratu aurretan ere egoera irakur daiteke;
- irudien tamainak muga finko bat du; bide-taulerik ez da 32 erregistro baino gehiagoko; ez da bide-kopuruarekiko linealki hazten.

Iritea hiru zatitan banatzen da: `daemon`-ek portu entzuleak, sesio-kopurua eta isiltasunean irteeraren estrategia zerrendatzen ditu; `client`-ek aurkako aldea, sesio iraupena, fasea, rtt/galera, akumulatutako bidatza/jasotza eta bide-kopurua; `paths`-ek slot bakoitzean lane mota, egoera, rtt, galera, leihoa, zainda, akumulatutako bidatza/jasotza eta mutur lokal/aurkako helbideak. Terminalaren pean egoeraren arabera koloreztatzen da; terminal ez bada edo `--json` badu, testu hutsa edo JSON irten.

### Sare ahuleko berreskuratzea

Berreskuratzea lehenetsita gaituta dago, konfiguraziorik gabe. Bezeroa 600 ms isil egonik, harremana galdua dela kalkulatu eta ordena honetan berreskuratu:

1. Azken ezagutako hautagai-helbide berriarekin zuloa egitea (UDP, 2.5 segundoko aurrera);
2. Aldi berean aurkako aldea TCP konpartitutako portura zuzenean konektatu; lehenetsia irabazten du;
3. Biak huts egiten badira, SSH bidez berriro bootstrapping: urruneko `--serve-session` abiarazi, bi alderen azken zulo-egiteko fitxak trukatu, zerbitzaria bezeroaren helbide berriaren aldera berriro zuloa egitea, eta bide berria mpath sesio berean bero-joina (uuid aldatu gabe, urruneko PTY eta fluxu-egoera mantenduta).

Harremana galdu dela kalkultatzearen oinarria bezeroak jasotzen dituen mezuek dira. Isiltasuneko sesioak oker kalkulatzea saihesteko, prozesu demonioak isiltzean segundu bakoitzean egoera-sinkronizazioa (PTY) edo 2 byte-ko bihotz-tiketa (exec) bidaltzen du, eta bezeroaren bihotz-tiketa bakoitzari berehala erantzuten dio; benetan bidelikoz isiltasuna denean bakarrik sartu berreskutatzean. 3. pausoa SSH bide normal baten TCP irteera erabiltzen du hautagai-helbideak berrirenegoziatzeko; zerbitzaria uuid bereko `CreateSession`-en potentziala da, berriro zuloa egiten du, baina ez da sesioa berreraikitzen. Berreskuratze bakarraren aurrera totala 60 segundokoa da; huts egin ondoren 2/3/5/8/10 segundoko atzerapenekin berriro saiatu.

Zerbitzariaren sesioa jada ez badago (adibidez, urruneko `--timeout` irabasi denean edo prozesu demonioa berrabiarazi denean), bootstrapping berriak sesio berria sortuko du; bide zaharreko `conv_id` ez da bat etorri, berreskuratzea huts egingo du; une honetan `bbb --restart user@host` erabiliz garbitu eta berriro konektatu.

Diagnostika apagailuak (erabilera normala ez jarri): `BBB_ROAM_TEST_SEC=<segundu>` sesioa segundu horretara iristean berreskuratzea zehazki exekutzeko; `BBB_ROAM_TEST_SSH_ONLY=1` lehen bi pausoak saltzak, SSH bide bidez bootstrapping berriko bidea soilik.

### Prozesu demonioa eta segurtasuna

- Soketa-karaktere normalizatu ondoren jabea eta `0700` permisuek balioztatzen dira; soka bera `0600` da.
- Lehenengo paketa aurretik `SO_PEERCRED` (Linux) / `getpeereid` (macOS) bidez UID desberdineko bezeroak ezarri.
- Prozesu demonioak komando lerroko `--sock` eta bere bidea zehazki bat etorri diren, eta aurkako aldeak amaitu edo erantzun ez duen soka zaharrak soilik hartu.
- Linuxek `pidfd_open` + `pidfd_send_signal` erabiltzen du; Unix besteak atzealdean identitatea berriro egiaztatzen dute, PID berrerabilera ekarriko duen TOCTOU kenduz.
- PTY sarrera, exec stdin (Unix) eta prozesu demonioaren irteera ilara guztietan 4 MiB atzela-puntsio muga jarrita, blokeoa edo osoko makina eragitea saihesteko.

## Prestazio-ebaluazio xehetasunak

${ ./bench/detail.md }
