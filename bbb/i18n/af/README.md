# Kruisplatform, meerpad-swaknetwerkterminal

`bbb` is 'n kruisplatform swaknetwerk-interaktiewe terminal en enkellyn-opdragsuitvoeringstoep. Dit gebruik [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) om die SSH-beheervlak-aanloop te voltooi en outomaties 'n verre sessie te begin, gebruik [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) om gelyktyd UDP-gaatboring op vier kanale (publiek IPv4 / IPv6, oordaknetwerk en LAN) en gedeelde TCP-aggregasie te probeer, terwyl [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) statussinkronisasie, kurse-styldeurslaan en plaaslike sleutelvoorspelling verskaf.

Alle sessies deel dieselfde agtergrond-daemon-poortpool. Na Wi-Fi- en selulêre-netwerk-skakeling of tydelike afsondering word outomaties weer geboor en die oorspronklike sessie herstel, sonder om die verre terminal te verlaat of `tmux` te herlaai.

## Werkverrigtingvergelyking

${ ./bench/overview.md }

## Installasie

Voer `bbb` gelyktyd aan beide kante uit. Kan na bou in hierdie stoor binne `~/.config/action` versprei word, of plaaslik direk gekompileer word:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Gebruik

Die sintaks vir interaktiewe aanmelding en enkellyn-opdragte stem ooreen met `ssh`; wanneer TTY en 'n verre opdrag tegelyk present is, word 'n PTY outomaties toegewys of oorgeslaan volgens SSH-konvensie.

```bash
# Interaktiewe aanmelding by 'n verre terminal
bbb user@host

# Verre enkellyn-opdragsuitvoering (geen PTY-toewysing)
bbb user@host ls -la

# Dwang PTY-toewysing vir 'n verre interaktiewe program
bbb -t user@host tmux attach

# Direkte verbinding na 'n bekende daemonsokkete en sessie-UUID sonder SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Herlaai die verre daemon (voer uit na die verre bbb opgegradeer is)
bbb --restart user@host

# Herlaai slegs die plaaslike daemon
bbb --restart

# Beheer die plaaslike bbb-proses, verbindings en gaatboringsstatus
bbb --status

# Beheer ook die verste gasheerstatus (haal 'n enkele opname via SSH)
bbb --status user@host

# Masjiene-lesbare uitvoer
bbb --status --json
```

Wanneer die opstartprotokole van die klient en die verre `bbb` nie ooreenstem nie, word 'n weergawe-ongeskiktheid direk tydens die aanloopfasie gemeld; daar is geen stilletjige terugval nie. Na opgradering van die binêre lêers aan beide kante, gebruik `bbb --restart user@host` om die verre daemon te laat oorgaan na die nuwe binêre lêer; herlaaiing beëindig die lopende sessies op daardie daemon.

### Opdragreëlparameters

- `-t`, `--tty`: Dwang 'n pseudo-terminal selfs wanneer 'n verre opdrag gespesifiseer is.
- `-T`, `--no-tty`: Deaktiveer pseudo-terminal-toewysing; kan nie met `-t` gemeng word nie.
- `-p`, `--port <PORT>`: Overskryf die verre SSH-poort.
- `-i`, `--identity <PATH>`: Spesifiseer die pad na die SSH-privaatsleutel.
- `--ssh-host-key <POLICY>`: SSH-gasheersleutelpolitiek; keuses: `strict`, `accept-new` (standaard), `no`.
- `--remote-bin <BIN>`: Die naam van die `bbb`-uitvoerbare lêer wat die verre kant via SSH begin; standaard is `bbb`.
- `--predict <MODE>`: Plaaslike echo-voorspelling; keuses: `always` (standaard), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Aantal UDP-porte wat per adresfamilie gelyktyd ge-bind word, reikswye `1..=8`, standaard `4`.
- `--tcp-only`: Deaktiveer UDP-gaatboring; gebruik die gedeelde TCP-kanaal direk.
- `--timeout <SEC>`: Aantal sekondes na nul hartslag en nul datapakkontak voordat die verre sessie-PTY herwin word; standaard `86400`, `0` beteken geen herwinnings nie.
- `--daemon-idle <SEC>`: Aantal sekondes nadat die sessieaantal nul bereik voordat die daemon opgehou en sokkete verwyder word; standaard `60`, `0` beteken permanent.
- `--sock <PATH>`: Overskryf die Unix-sokkete-pad van die plaaslike gebruikersvlak-daemon.
- `--restart`: Herlaai die gebruikersvlak-daemon; met `[user@]host` word die daemon op daardie gasheer via SSH herlaai; sonder word die plaaslike herlaai.
- `--direct <ADDR>`: Direkte verbinding na die UDP/TCP-eindpunte van 'n lopende daemon sonder SSH.
- `--uuid <HEX>`: 32-tekens-heksadesimale sessiesleutel wat saam met `--direct` gebruik word.
- `--status`: Gee die plaaslike daemon- en sessiestatus uit; met `[user@]host` word ook die verste status uitgegee.
- `--json`: Gee `--status` of `--ls`-resultate in JSON-uitvoer.
- `--daemon`: Begin eksplisiet in agtergrond-gedeelde-poort-daemon-modus.
- `--serve-session`: Voer `MPCTL1`-raam-aanloop uit via standartaanvoer/standaarduitvoer; plaas 'n enkele sessie onder die gebruikersvlak-daemon.
- `--ls`: Lys die lewende sessies in die plaaslike gebruikersvlak-daemon op.
- `--attach <ID>`: Herkonneer aan 'n lewende plaaslike sessie-PTY en sinkroniseer die volle skerm vanaf raam 0; in 'n TTY kan `Ctrl-^ d` die verre sessie behou en loskoppel, `Ctrl-^ .` skeur.
- `--kill <ID>`: Beëindig die gespesifiseerde 32-tekens-heksadesimale sessie-ID se lewende sessie.

### Statusbevestiging

`bbb --status` lees die versiebeelde wat elke proses in die uitvoeringsdirectory skryf, standaard `<socket 目录>/bbb-stat/<pid>.stat`, word elke sekonde verfris, en geskrap wanneer 'n proses eindig of 30 sekondes onbereikbaar is. Daarom:

- Daar is geen nuwe IPC-beskikkinge tussen `--status` en die daemon nie, en dus ook geen protokolweergawe-koppeling nie;
- Status is steeds leesbaar terwyl die daemon gestuur is of voor netwerkherstel;
- Opnamegrootte het 'n vaste maksimum; die padtabel bevat hoogstens 32 inskrywings en swel nie lineêr met padgetal nie.

Uitvoer is in drie afdelings: `daemon` lys luisterende porte, sessieaantal en idle-opshoepolitiek; `klient` lys tegenparty, sessieduur, fase, rtt/verlies, kumulatiewe stuur/ontvang en padgetal; `pads` lys per slot die baan-tipe, status, rtt, verlies, venster, in-flight, kumulatiewe stuur/ontvang en plaaslike/tegenparty-adresse. In 'n terminal word per status gekleur; in nie-terminal of met `--json` word plattekst of JSON uitgegee.

### Swaknetwerkherstel

Herstel is standaard geaktiveer, geen konfigurasie nodig nie. Wanneer die klient vir 600 ms stilbly, word dit as onbereikbaar beskou; herstel volg hierdie volgorde:

1. Gebruik die laas bekende kandidate-adresse om weer te boor (UDP, 2,5 s begroting);
2. Gelyktyd direk met die tegenparty se gedeelde TCP-poort koppel; die eerste sukses wen;
3. Wanneer albei misluk, word die SSH-aanloop herhaal: begin die verre `--serve-session`, ruil die nuutste gaatboringsprofiele uit, die bediener boor na die klient se nuwe adresse, en die nuwe skakel word warm by dieselfde mpath-sessie gevoeg (UUID ongewysig, verre PTY en stroomstatus behou).

Die oordeel vir onbereikbaarheid berus op berigte wat die klient ontvang. Om leë sessies teen onteregte herwinning te beskerm, stuur die daemon elke sekonde gedwonge statussinkronisasie (PTY) of 'n 2-byt hartslag (exec) tydens idle, en beantwoord onmiddellik elke klienthartslag; slegs ware tweerigting-stille staat betree herstel. Stap 3 steun op 'n gewone uitgaande TCP-SSH om kandidate-adresse te onderhandel; die bediener se `CreateSession` vir dieselfde UUID is idempotent, dit boor slegs weer sonder om die sessie te herstel. Enkele herstelbegroting is 60 sekondes; mislukkings word met 2/3/5/8/10 s uitstallings herprobeer.

Wanneer die bediener se sessie nie meer bestaan nie (byvoorbeeld dat die verre `--timeout` verstryk het of die daemon herlaai is), skep die heraanloop 'n nuwe sessie; die ou skakel se `conv_id` stem nie meer ooreen nie, en herstel misluk; gebruik dan `bbb --restart user@host` om op te ruim en weer te koppel.

Diagnostiese skakels (stel nie in normale gebruik nie): `BBB_ROAM_TEST_SEC=<sek>` dwang een keer herstel wanneer die sessie daardie sekondetel bereik; `BBB_ROAM_TEST_SSH_ONLY=1` slaan die eerste twee stappe oor en gebruik slegs SSH-heraanloop.

### Daemon en sekuriteit

- Die sokketedirectory word genormaliseer en die eienaarskap en `0700`-regs bevestig; die sokkete self is `0600`.
- Voor die eerste pakke word kliënte met 'n ander UID via `SO_PEERCRED` (Linux) / `getpeereid` (macOS) afgeblokkeer.
- Die daemon neem slegs verouderde sokkete oor wat presies ooreenstem met die opdragreël-`--sock` en sy eie pad, en waarvan die tegenparty reeds opgehou of nie reageer nie.
- Linux gebruik `pidfd_open` + `pidfd_send_signal`; ander Unix-sisteme bevestig identiteit in die agtergrond, om PID-hergebruik-TOCTOU uit te skakel.
- PTY-aanvoer, exec stdin (Unix) en die daemon-uitvoerwenster het almal 'n 4 MiB agterdruk-maksimum om blokkering of stelsel-oorspoeling te voorkom.

## Werkverrigtingstoetsbesonderhede

${ ./bench/detail.md }
