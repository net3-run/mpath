# Šķērslauka daudzceļu vājas tīkla termināls

`bbb` ir šķērslauka vājas tīkla interaktīvais terminālis un vienrindu komandu izpildes rīks. Tas ar [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) veic SSH kontroles plaknes inicializāciju un automātiski palaiš attālās sesijas, caur [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) vienlaikus mēģina publiskā tīkla IPv4 / IPv6, seguma tīkla un LAN četru kanālu UDP caurlaides un kopīgo TCP agregāciju, bet [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) nodrošina stāvokļa sinhronizāciju, kursora stilu caurlaidi un lokālo taustiņu prognozi.

Visas sesijas koplieto to pašu fona deimona portu pulku. Pēc Wi-Fi un šūnsviļņu tīkla pārslēgšanās vai īslaicīgas tīkla pārtrūkuma automātiski tiek atkārtoti urbtas caurlaides un atjaunota sākotnējā sesija, bez attālā termināla izziešanas vai `tmux` pārlādēšanas.

## Veiktspējas salīdzinājums

${ ./bench/overview.md }

## Instalēšana

Abos galos vienlaikus palaidiet `bbb`. Pēc būvēšanas no šīs repositoijas var izplatīt saskaņā ar `~/.config/action` konfigurāciju, vai tieši lokāli kompilēt:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Lietošana

Interaktīvās pieteikšanās un vienrindu komandu sintakse ir tāda pati kā `ssh`; sastopot TTY un attālās komandas, PTY tiek automātiski piešķirts vai izlaists saskaņā ar SSH konvencijām.

```bash
# Interaktīva pieteikšanās attālajā terminālī
bbb user@host

# Attālās vienrindu komandas izpilde（bez PTY piešķiršanas）
bbb user@host ls -la

# Piespiedu PTY piešķiršana, lai pārietu attālajā interaktīvajā programmā
bbb -t user@host tmux attach

# Tieša savienojums ar zināmo deimona portu un sesijas UUID, bez SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Attālā deimona restartēšana（pēc attālā bbb atjaunināšanas izpildīt）
bbb --restart user@host

# Restartēt tikai lokālo deimonu
bbb --restart

# Skatīt lokālā bbb procesu, savienojumus un caurlaides stāvokli
bbb --status

# Vienlaikus skatīt attālās resnes stāvokli（ar SSH izgūt vienu momentuzņēmumu）
bbb --status user@host

# Mašīnai lasāma izvade
bbb --status --json
```

Ja klients un attālā `bbb` inicializācijas protokols nav saskaņots, inicializācijas fāzē tiks tieši ziņots par versijas nesaskaņu, bez klusās degradācijas. Pēc abas puses bināru atjaunināšanas izmantojiet `bbb --restart user@host`, lai attālais deimons pārietu uz jaunāko bināru; restartēšana izbeigs uz šī deimona darbojošās sesijas.

### Komandrindu argumenti

- `-t`, `--tty`：pat norādot attālo komandu, piespiedu piešķir pseidotermiņu.
- `-T`, `--no-tty`：atslēg pseidotermiņa piešķiršanu, nevar lietot kopā ar `-t`.
- `-p`, `--port <PORT>`：pārslogo attālo SSH portu.
- `-i`, `--identity <PATH>`：norāda SSH privātās atslēgas ceļu.
- `--ssh-host-key <POLICY>`：SSH resnes atslēgas politika, opcijas: `strict`, `accept-new`（noklusēti）, `no`.
- `--remote-bin <BIN>`：attālā caur SSH palaikamā `bbb` izpildāmā faila nosaukums, noklusēti `bbb`.
- `--predict <MODE>`：lokālā echo prognoze, opcijas: `always`（noklusēti）, `adaptive`, `never`, `experimental`.
- `--ports <N>`：katrai adreses saimenei vienlaikus saistīto UDP portu skaits, diapazons `1..=8`, noklusēti `4`.
- `--tcp-only`：atslēg UDP caurlaides, tieši lieto kopīgo TCP kanālu.
- `--timeout <SEC>`：sekundes bez sirdsdarbības un datu pakas saziņas, pēc kurām tiek atgūta attālās sesijas PTY, noklusēti `86400`, `0` nenozīmē atgūšanu.
- `--daemon-idle <SEC>`：sekundes pēc sesiju skaita kļūšanas par nulli, deimons iziet un noņem soketu, noklusēti `60`, `0` nozīmē pastāvīgu darbību.
- `--sock <PATH>`：pārslogo lokālā lietotāja līmeņa deimona Unix soketa ceļu.
- `--restart`：restartē lietotāja līmeņa deimonu; ar `[user@]host` caur SSH restartē šo resni, bez tā restartē lokāli.
- `--direct <ADDR>`：bez SSH, tieši savienojas ar darbojošā deimona UDP/TCP galapunktiem.
- `--uuid <HEX>`：32 bitu sešpadsmitkaita sesijas atslēga, lietojama kopā ar `--direct`.
- `--status`：izdod lokālā deimona un sesiju stāvokli; ar `[user@]host` vienlaikus izdod arī attālā stāvokli.
- `--json`：izdod `--status` vai `--ls` rezultātus JSON formātā.
- `--daemon`：eksplīti palaiž fona kopīgo portu deimona režīmā.
- `--serve-session`：caur standarta ievadi/izvadi izpilda `MPCTL1` kadru inicializāciju, nododot vienu sesiju lietotāja līmeņa deimonam.
- `--ls`：uzskaita aktīvās sesijas lokālajā lietotāja līmeņa deimonā.
- `--attach <ID>`：atkārtoti pievienojas lokālās aktīvās sesijas PTY un no 0. kadrā pilnekrāna sinhronizē ekrānu; TTY var izmantot `Ctrl-^ d`, lai saglabātu attālo sesiju un atdalītos, un `Ctrl-^ .`, lai atvienotos.
- `--kill <ID>`：izbeidz norādītās 32 bitu sešpadsmitkaita sesijas ID aktīvo sesiju.

### Stāvokļa apskate

`bbb` --status lasa katra procesa rakstītos versijotos momentuzņēmumus izpildes direktorijā, noklusēti `<socket 目录>/bbb-stat/<pid>.stat`, atsvaidzināts katru sekundi, tīrīts pēc procesa iziešanas vai 30 sekunžu kontakta trūkuma. Tāpēc:

- `--status` starp to un deimonu nav jaunu IPC ziņojumu, līdz ar to nav protokola versijas saistītuma;
- stāvokli var lasīt pat, ja deimons ir apakālies, vai pirms tīkla atjaunošanas;
- Momentuzņēmuma izmēram ir fiksēts augšējais limits; ceļu tabulā maksimāli 32 ieraksti, neaug lineāri ar ceļu skaitu.

Izvade ir trīs daļās: `daemon` uzskaita klausīšanās portus, sesiju skaitu un bezdarbības iziešanas politiku; `client` uzskaita pretīpo, sesijas ilgumu, fāzi, RTT/pak zaudējumus, kumulatīvo saņemto/atsūto un ceļu skaitu; `paths` pēc slot uzskaita joslas tipu, stāvokli, RTT, pak zaudējumus, logu, in-flight, kumulatīvo saņemto/atsūto un lokālo/pretējo adresi. Terminālī krāsotas pēc stāvokļa, ne-terminālī vai ar `--json` izvada vienkāršu tekstu vai JSON.

### Vājas tīkla atjaunošana

Atjaunošana ir ieslēgta noklusēti, konfigurācija nav nepieciešama. Klienta 600 ms klusums tiek uzskatīts par kontakta zudumu; atjaunošana notiek šādā secībā:

1. Atkārtoti urbt caurlaides ar pēdējo zināmo kandidātu adresi（UDP, 2,5 sekunžu budžets）;
2. Vienlaikus tieši savienojas ar pretinieka kopīgo TCP portu; pirmais, kas izdodas, uzvar;
3. Abiem neizdozoties, atkārtota inicializācija caur SSH: palaist attālo `--serve-session`, apmainīties ar abu pusē jaunākajiem caurlaides profiliem, serveris atkārtoti urb cauri klienta jaunajai adresei un karst pievieno jauno saikni tajā pašā mpath sesijā（uuid nemainās, attālais PTY un plūsmas stāvoklis saglabājas）.

Kontakta zuduma kriterijs ir pakas, kas saņemtas klientā. Lai izvairītos no tukšo sesiju kļūdainas noteikšanas, deimons bezdarbības laikā katru sekundi piespiedu nosūta vienu stāvokļa sinhronizāciju（PTY） vai 2 baitu sirdsdarbību（exec） un nekavējoties atbild uz katra klienta sirdsdarbību; tikai patiešams divvirzku klusums aktivizē atjaunošanu. 3. solis balstās parasto izejošo TCP caur SSH, lai pārrunotu kandidātu adreses; serveris ir idempents `CreateSession` ar to pašu uuid — tikai atkārtoti urb cauri, neceļ sesiju no jauna. Vienas atjaunošanas kopējais budžets ir 60 sekundes; pēc kļūdas atkārto ar 2/3/5/8/10 sekunžu atlikšanu.

Kad servera sesija vairs neeksistē（piem., attālā `--timeout` ir beidzies vai deimons ir restartēts）, atkārtota inicializācija izveidos jaunu sesiju, vecās saiknes `conv_id` vairs neatbilst, atjaunošana neizdodas; šajā gadījumā izmantojiet `bbb --restart user@host`, lai notīrītu un atkārtoti savienotos.

Diagnostikas slēdži（normāla lietošana nenovieto）: `BBB_ROAM_TEST_SEC=<sekundes>` pie šī sesijas sekundēm piespiedu izpilda vienu atjaunošanu; `BBB_ROAM_TEST_SSH_ONLY=1` izlaiž pirmos divus soļus, lieto tikai SSH atkārtotu inicializāciju.

### Deimons un drošība

- Pēc soketa direktorijas normalizācijas pārbauda īpašnieku un `0700` atļaujas; pats sokets ir `0600`.
- Pirms pirmās pakas caur `SO_PEERCRED`（Linux） / `getpeereid`（macOS） notver citu UID klientu.
- Deimons pārņem tikai komandrindas `--sock` un sava ceļa precīzi sakritīgas, kā arī senas soketes, kuru pretinieks ir izietis vai nereaģē.
- Linux izmanto `pidfd_open` + `pidfd_send_signal`; pārējie Unix fonā pārbauda identitāti, izdzēšot PID atkārtotas izmantošanas TOCTOU.
- PTY ievadēm, exec ievadēm（Unix） un deimona izvades rindām visiem iestata 4 MiB atpakaļspiediena limitu, lai izvairītos no bloķēšanas vai visas mašīnas apgrūtināšanas.

## Veiktspējas izvērtējuma sīkraksts

${ ./bench/detail.md }
