# Daugiaplatformis daugiakelis terminalas silpnoje tinkle

`bbb` – daugiaplatformis silpno tinkle interaktyvusis terminalas ir vieno eilutės komandų vykdytojas. Jis su [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) atlieka SSH valdymo plano paleidimą ir automatiškai paleidžia nutolusią sesiją, per [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) vienu metu bandydama viešojo IPv4 / IPv6, overlay tinklo ir LAN keturių kanalų UDP angų pralaužimą bei bendrą TCP agregaciją, o [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) teikia būsenos sinkronizavimą, kursoriaus stiliaus perdavimą ir vietinę klavišų prognozę.

Visos sesijos bendrina tą patį foninio demono portų baseklę. Perėjus tarp Wi-Fi ir ląstelinio ryšio arba laikinai nutrūkus ryšiui, angos automatiškai pralaužiamos iš naujo ir atstatoma ankstesnė sesija – nereikia išeiti iš nutolusio terminalo ar pakrauti `tmux` iš naujo.

## Darbo našumo palyginimas

${ ./bench/overview.md }

## Diegimas

Abi galuose vienu metu vykdyti `bbb`. Po šio repositoirejo surinkimo galima pasidalinti pagal `~/.config/action` konfigūraciją arba tiesiog kompiliuoti vietinis:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Naudojimas

Interaktyvojo prisijungimo ir vieno eilutės komandų sintaksė sutampa su `ssh`; susidūrus su TTY ir nutolusia komanda pagal SSH taisykles automatiškai skiriamas arba praleidžiamas PTY.

```bash
# Interaktyvus nuotolinio terminalo prisijungimas
bbb user@host

# Nuotolinės vieno eilutės komandos vykdymas (PTY neskiriamas)
bbb user@host ls -la

# Priverstinis PTY skyrimas, kad būtų paleistas nuotolinis interaktyvus programos
bbb -t user@host tmux attach

# Tiesioginis junginys prie žinomo demono ir sesijos UUID be SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Nutolusio demono paleidimas iš naujo (vykdoma atnaujinus nutolusią bbb)
bbb --restart user@host

# Paleisti iš naujo tik vietinį demoną
bbb --restart

# Pažiūrėti vietinio bbb procesų, ryšių ir angų būseną
bbb --status

# Tuo pačiu metu peržiūrėti nutolusio kompiuterio būseną (SSH perkeliamas vienas vaizdas)
bbb --status user@host

# Mašinai suprantamas išvesties formatas
bbb --status --json
```

Kai kliento ir nutolusio `bbb` paleidimo protokolas nesutampa, paleidimo etape tiesiogiai pranešama apie versijų nesutapimą – tylus atjungimas nevyksta. Atnaujinus abi galų binarysius, naudokite `bbb --restart user@host`, kad nutolusis demonas pradėtų naudoti naują binarysą; paleidimas iš naujo sustabdo šiame demonstrui priskirtas aktyvias sesijas.

### Komandinės eilutės parametrai

- `-t`, `--tty`: net jei nurodyta nutolusia komanda, priverstinai skiriama pseudo terminalas.
- `-T`, `--no-tty`: išjungia pseudo terminalo skyrimą, negalima derinti su `-t`.
- `-p`, `--port <PORT>`: persidengia nutolusį SSH portą.
- `-i`, `--identity <PATH>`: nurodo SSH privataus rakto kelią.
- `--ssh-host-key <POLICY>`: SSH priekinio rakto politika, galimi `strict`, `accept-new` (numatytasis), `no`.
- `--remote-bin <BIN>`: nutolus per SSH paleidžiamo `bbb` vykdomojo failo pavadinimas, numatytas `bbb`.
- `--predict <MODE>`: vietinis atvaizdavimo prognozavimas, galimi `always` (numatytasis), `adaptive`, `never`, `experimental`.
- `--ports <N>`: vienu metu prie kiekvieno adreso šeimos prisijungtų UDP portų skaičius, diapazonas `1..=8`, numatytas `4`.
- `--tcp-only`: išjungia UDP angų pralaužimą, tiesiogiai naudoja bendrą TCP kanalą.
- `--timeout <SEC>`: sekundžių skaičius, po kurio, nebūnant jokių signalų ar duomenų paketų, nutolios sesijos PTY bus atšauktas, numatytas `86400`, `0` – neatšaukiama.
- `--daemon-idle <SEC>`: sekundžių skaičius, po kurio, sesijų skaičiui pasiekus nulį, demonas baigia veikti ir pašalina sokelį, numatytas `60`, `0` – veikia nuolat.
- `--sock <PATH>`: persidengia vietinio vartotojo lygio demono Unix sokelio kelią.
- `--restart`: paleisti vartotojo lygio demoną iš naujo; nurodžius `[user@]host` per SSH paleidžiamas iš naujo tas kompiuteris, nenurodžius – vietinis.
- `--direct <ADDR>`: be SSH tiesiogiai jungtis prie veikiančio demono UDP/TCP galų.
- `--uuid <HEX>`: 32-skaitmenų šešiasdešimtainis sesijos raktas, naudojamas kartu su `--direct`.
- `--status`: išveda vietinio demono ir sesijų būseną; nurodžius `[user@]host` kartu išvedama nutolios būsena.
- `--json`: `--status` arba `--ls` rezultatus išveda JSON formatu.
- `--daemon`: išriškiai paleisti foninio bendrų portų demono režimu.
- `--serve-session`: per standartinę įvestį/išvestį vykdyti `MPCTL1` rėmelių paleidimą, perduodant vienkartinę sesiją vartotojo lygio demonui.
- `--ls`: išvesti gyvų sesijų sąrašą vietiniame vartotojo lygio demonui.
- `--attach <ID>`: prisijungti prie vietinio gyvos sesijos PTY ir iš naujo sinkronizuoti visą ekraną nuo 0 rėmelio; TTY galima `Ctrl-^ d` palikti nutolios sesiją ir atsijungti, `Ctrl-^ .` nutrūkti.
- `--kill <ID>`: nutraukti nurodyto 32-skaitmenio šešiasdešimtainio sesijos ID gyvą sesiją.

### Būsenos peržiūra

`bbb --status` skaito kiekvieno proceso veiklos kataloge užrašytus versuotus vaizdus, numatytas `<socket 目录>/bbb-stat/<pid>.stat`, atnaujinamas kas sekundę, valomas baigus procesą arba prabėgus 30 s be ryšio. Todėl:

- `--status` ir demonas tarpusavyje nenaudoja naujų IPC pranešimų, todėl protokolo versijos derinimas nereikalingas;
- neteis išjungus ar atstatant tinklą būsena vis tiek skaitoma;
- vaizdo dydis turi fiksuotą viršutinę ribą, kelio lentelė – ne daugiau kaip 32 įrašai, neauga tiesiškai su kelio skaičiumi.

Išvestė suskirstyta į tris dalis: `daemon` išvardija laukiančius portus, sesijų skaičių ir neveiklos baigimo politiką; `client` išvardija priešingą galą, sesijos trukmę, etapą, rtt/praradimus, bendrą siųstą/gautą duomenų kiekį ir kelių skaičių; `paths` pagal slot išvardija lane tipą, būseną, rtt, praradimus, langą, skrydžio paketus, bendrą siųstą/gautą kiekį bei vietinės/priešingos galos adresus. Terminalui pagal būseną parenkamos spalvos, netekstiniams terminalams ar `--json` išvedamas plokščias tekstas arba JSON.

### Atsigavimas silpnoje tinkle

Atsigavimas numatytai įjungtas, konfigūracijos nereikia. Klientui nutylos per 600 ms laikoma, kad ryšys nutrūko, ir atstatymas vykdomas šia tvarka:

1. angos pralaužiamos iš naujo naudojant paskutinį žinomą kandidatą adresą (UDP, 2,5 s biudžetas);
2. tuo pačiu metu tiesiogiai jungiamasi prie priešingos galos bendro TCP porto – laimėja tas, kuris pirmas sėkmingai sujungė;
3. kai abu pabunda iš naujo paleidžiamas per SSH: nutolus paleidžiamas `--serve-session`, keičiamas abiejų pusių naujausias angų pralaužimo profilis, serveris pralaužia angą naujam kliento adresui, o naujas kanalas karštai įterpiamas į tą pačią mpath sesiją (uuid nesikeičia, nutolus PTY ir srauto būsena išsaugoma).

Nutrūkimo nustatymo pagrindas – kliento gauti pranešimai. Kad laisvos sesijos nebūtumėnt klaidingai nustatytos, demonas neveiklos metu kas sekundę priverstinai siunčia būsenos sinkronizavimą (PTY) ar 2 baitų signalą (exec) ir nedelsdamas atsako į kiekvieną kliento signalą; tik kai abi pusės tikroju tylos režimu, prasideda atsigavimas. 3 žingsnis remiasi SSH kaip įprastu išoriniu TCP, per kurį derybos dėl naujų kandidatų adresų atnaujintos, serveris to paties uuid `CreateSession` idempotinis – tik pralaužiamos angos, sesija nesukuriama iš naujo. Vieno atsigavimo bendras biudžetas – 60 s, nesėkmei atvejame bandymai kartojami su 2/3/5/8/10 s atšakomis.

Kai serverio sesija jau nebeegzistuoja (pvz., nutolus `--timeout` baigėsi arba demonas paleistas iš naujo), perkraunimas sukuria naują sesiją, sena grandinės `conv_id` nebeprasideda ir atsigavimas nepavyksta; tokiu atveju valymui ir perkraunimui naudoti `bbb --restart user@host`.

Diagnostinis jungiklis (įprastai nenaudoti): `BBB_ROAM_TEST_SEC=<sekundės>` po nurodyto sekundžių skaičiaus nuo sesijos pradžios priverstinai atlieka vieną atkūrimą; `BBB_ROAM_TEST_SSH_ONLY=1` praleidžia pirmuosius du žingsnius ir atlieka tik SSH pakartotinį prisijungimą.

### Demonas ir saugumas

- Sokelių katalogui supaprastintam patikrinamas savininkas ir `0700` teisės, pats sokelis – `0600`.
- Prieš pirmąjį paketą pagal `SO_PEERCRED` (Linux) / `getpeereid` (macOS) blokuojami kito UID klientai.
- Demonas perima tik komandinės eilutės `--sock` ir savo kelio tiksliai atitinkančius, o priešinga pusė jau baigusi veikti arba neatšakoančius senus sokelius.
- Linux `pidfd_open` + `pidfd_send_signal`, kitiems Unix fone patikrinama tapatybė, panaikinamas PID persikrovimo TOCTOU.
- PTY įvedimas, exec standartinė įvestis (Unix) ir demono išvesties eilė – 4 MiB atgalinio slėgio viršutinė riba, kad nebūtų užblokuotas ar neįtemptas visas kompiuteris.

## Darbo našumo vertinimo detalės

${ ./bench/detail.md }
