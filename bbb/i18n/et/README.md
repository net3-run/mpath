# Ristplatvormiline mitmesuunaline nõrga võrguga terminal

`bbb` on ristplatvormiline nõrga võrguga interaktiivne terminal ja üheraadeline käsu täitmise tööriist. See kasutab [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) SSH kontrolltasandi algatamiseks ja kaug sessiooni automaatsel käivitamisel, [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) kaudu proovib samal ajal avaliku võrgu IPv4 / IPv6, overlay-võrgu ja LAN kaudu neljakaanalist UDP auke puurimist ning jagatud TCP agregatsiooni, [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) pakub olekussünkroonimist, kursori stiili läbiva edastamist ja lokaalset klahvivajutuste ennustamist.

Kõik sessioonid jagavad sama taustaprotsessi portide pungi. Wi-Fi ja rakendevõrgu vahetamisel või ajutise võrguühenduse katkemisel toimub automaatselt uuesti auke puurimine ja algne sessoon taastub, ilma et oleks vaja kaug terminalist väljuda või `tmux` uuesti laadida.

## Jõudluse võrdlus

${ ./bench/overview.md }

## Paigaldamine

Mõlemal otsal töötab `bbb` korraga. Pärast selle repositooriumi koostamist saab jagada vastavalt `~/.config/action` konfiguratsioonile või koostada otse lokaalselt:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Kasutamine

Interaktiivse sisselogimise ja üheraadeline käsu süntaks on sama nagu `ssh`-l; TTY ja kaug käsu puhul jagatakse PTY-d automaatselt SSH kokkulepete kohaselt või jäetakse vahele.

```bash
# Interaktiivne sisselogimine kaugterminali
bbb user@host

# Kaug üheraadeline käsu täitmine (ilma PTY jagamiseta)
bbb user@host ls -la

# Sündi PTY jagamine kaug interaktiivse programmi sisse sisenemiseks
bbb -t user@host tmux attach

# Otseühendus teadaoleva protsessi portide ja sessiooni UUID-ga, ilma SSH-i kasutamata
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Kaug protsessi taaskäivitamine (täida pärast kaug bbb uuendamist)
bbb --restart user@host

# Taaskäivita ainult lokaalset protsessi
bbb --restart

# Vaata lokaalse bbb protsessi, ühenduste ja auke puurimise olekut
bbb --status

# Vaata kaug võrgu olekut korraga (ühe snapshotsi hankimine SSH-i kaudu)
bbb --status user@host

# Masinaleetav väljund
bbb --status --json
```

Kui kliendi ja kaug `bbb` algatamiskokkuleppe versioonid ei klappi, teavitatakse algatamisetapis otseselt versioonide mittesobivusest, ilma vaikese languseta. Pärast mõlema otsa binääride uuendamist kasuta `bbb --restart user@host`, et kaug protsess lülituks üle uuele binäärile; taaskäivitamine lõpetab selle protsessi käivate sessioonid.

### Käsurea parameetrid

- `-t`, `--tty`: Sündi psäudoterminali jagamine isegi siis, kui on määratud kaug käsk.
- `-T`, `--no-tty`: Psäudoterminali jagamise keelamine, ei saa kasutada koos `-t`-ga.
- `-p`, `--port <PORT>`: Ülekiri kaug SSH port.
- `-i`, `--identity <PATH>`: Määrata SSH isikliku võtme asukoht.
- `--ssh-host-key <POLICY>`: SSH hosti võtme poliitika, valikud `strict`, `accept-new` (vaikimisi), `no`.
- `--remote-bin <BIN>`: Kaug `bbb` täiteviku nimi, mis käivitatakse SSH-i kaudu, vaikimisi `bbb`.
- `--predict <MODE>`: Lokaalset tagasiannuse ennustamine, valikud `always` (vaikimisi), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Samal ajal igale aadressiperhele sidestatud UDP portide arv, vahemik `1..=8`, vaikimisi `4`.
- `--tcp-only`: UDP auke puurimise keelamine, otse jagatud TCP kanali kasutamine.
- `--timeout <SEC>`: Sekundid, mille järel nullil südamelööbil ja nullil andmepakettidel kaug sessiooni PTY vabastatakse, vaikimisi `86400`, `0` ei vabasta.
- `--daemon-idle <SEC>`: Sekundid, mille järel sessioonide arvu nulli langekul protsess lõpetab töö ja eemaldab soketi, vaikimisi `60`, `0` püsib.
- `--sock <PATH>`: Ülekiri lokaalse kasutajatase protsessi Unix soketi asukoha.
- `--restart`: Kasutajatase protsessi taaskäivitamine; `[user@]host` lisamisel taaskäivitamine SSH-i kaudu sellel võrgul, ilma lisamiseta taaskäivitamine lokaalsel masinal.
- `--direct <ADDR>`: Otseühendus töötava protsessi UDP/TCP lõpppunkti, ilma SSH-i kasutamata.
- `--uuid <HEX>`: 32-kohaline kaheksakümne sessiooni võti, kasutatav koos `--direct`-ga.
- `--status`: Väljund lokaalse protsessi ja sessiooni oleku; `[user@]host` lisamisel väljund kaug oleku.
- `--json`: `--status` või `--ls` tulemuse väljund JSON formaadis.
- `--daemon`: Selgelt taustal jagatud portide protsessi režiimis käivitamine.
- `--serve-session`: `MPCTL1` raami algatamine standardse sisendväljundiga, ühe sessiooni üleminekuks kasutajatase protsessile.
- `--ls`: Lokaalse kasutajatase protsessi aktiivsete sessioonide loetelu.
- `--attach <ID>`: Lokaalse aktiivse sessiooni PTY uuesti ühendumine, raamist 0 alates kogu ekraani sünkroonimine; TTY-s on võimalik `Ctrl-^ d`-ga kaug sessiooni säilitada ja eralduda, `Ctrl-^ .`-ga ühendus katkestada.
- `--kill <ID>`: Määratud 32-kohalise kaheksakümne sessiooni ID aktiivse sessiooni lõpetamine.

### Oleku vaatanemine

`bbb --status` loeb iga protsessi töökausta kirjutatud versioonitud pildid, vaikimisi `<socket 目录>/bbb-stat/<pid>.stat>`, värskendatakse iga sekundi, puhastatakse 30 sekundit pärast protsessi lõppemist või ühenduse kaotamist. Seetõttu:

- `--status` ja protsessi vahel ei ole uusi IPC sõnumeid, seega puudub kokkuleppe versioonide seotus;
- Protsessi pseudo-surma või võrgu taastumise eelolekut on endiselt võimalik lugeda;
- Snapshotsi suurus on kindlalt piiratud, asukoha tabelil on maksimaalselt 32 kirjet, see ei laiene lineaarselt asukohtade arvu järgi.

Väljund on jagatud kolmeks: `daemon` loetleb kuuldepordi, sessioonide arvu ja aegumisel väljumise strateegia; `client` loetleb vastasmärgi, sessiooni kestuse, faasi, rtt/paketikadu, kokkuvõtte saadetud/vastuvõetud ja asukohtade arvu; `paths` loetleb sloti järgi lane tüübi, oleku, rtt, paketikadu, akna, transiidi käigus olevaid, kokkuvõtte saadetud/vastuvõetud ning lokaalse/vastasmärgi aadressi. Terminaalis värviandmine oleku järgi, mittenormaalsetes tingimustes või `--json` puhul väljund puhas tekst või JSON.

### Nõrga võrgu taastamine

Taastamine on vaikimisi sisselülitatud, konfiguratsiooni ei ole vaja. Kliendi vaikus 600 ms tähendab ühenduse kaotamist, taastamine toimub järgmises järjekorras:

1. Uuesti auke puurimine viimase teadaoleva kandi aadressiga (UDP, 2,5 sekundi eelarve);
2. Samal ajal otseühendus vastasmärgi jagatud TCP porta, esimene edu võidab;
3. Ebaõnnestumisel mõlema korral uuesti SSH kaudu algatamine: käivitada kaug `--serve-session`, vahendada mõlema poolt viimaseid auke puurimise dokumente, server puurib uuesti kanda kliendi uuele aadressile ja lisab uue linna sama mpath sessiooni kuuma (uuid ei muutu, kaug PTY ja voog olek säilitatakse).

Ühenduse kaotamist määratletakse kliendile sisenenud pakettide põhjal. Et vältida vaba sessiooni valesti määramist, sunnib protsess aeglusel perioodil iga sekundi ühe olekussünkroonimise (PTY) või 2 baiti südamelööbi (exec) saama ja vastab kohe iga kliendi südamelööbi; ainult tegelikult kahesuunaline vaikus käivitab taastuse. 3. samm sõltub SSH-i tavalisest väljumis TCP-st kandi aadresside uuesti läbirääkimisest, serveri sama uuid `CreateSession` on idempotentne, ainult uuesti auke puurimine, sessiooni taaskäivitamata. Üksikordse taastamise kogueluarve on 60 sekundit, ebaõnnestumisel taastatakse 2/3/5/8/10 sekundi backoffiga.

Kui serveri sessiooni enam ei ole (nt kaug `--timeout` tähtajaline või protsess taaskäivitamine), uuesti algatamine loob uue sessiooni, vana linna `conv_id` ei klapi enam, taastamine ebaõnnestub; sellisel juhul kasuta `bbb --restart user@host` puhastamiseks ja ühenduse taastamiseks.

Diagnostika lülitid (tavalisel kasutamisel ei tohi seada): `BBB_ROAM_TEST_SEC=<sekundid>` sunnib sessiooni sellele sekundile jõudmisel ühe taastuse teostama; `BBB_ROAM_TEST_SSH_ONLY=1` jätab vahele kaks esimest sammud ja läheb ainult SSH-i kaudu uuesti algatamisel.

### Protsess ja turvalisus

- Soketi kausta normaliseerimisel kontrollitakse omanikku ja `0700` lubadusi, sokett ise on `0600`.
- Esimese paketi eel blokeeritakse teise UID kliendid `SO_PEERCRED` (Linux) / `getpeereid` (macOS) järgi.
- Protsess võtab üle ainult käsurea `--sock` ja oma asukoha täpse vaste, ning vastasmärgi juba väljunud või mitte reageeriva vanamehe soketi.
- Linux kasutab `pidfd_open` + `pidfd_send_signal`, teised Unix taustal identifitseerimist uuesti kontrollib, kõrvaldades PID korduse toimuvastava TOCTOU.
- PTY sisend, exec stdin (Unix) ja protsessi väljund paigariidadele on määratud 4 MiB backpressure ülemmäära, vältimaks blokeerimist või kogu masina tõmbamist maha.

## Jõudlustestimise üksikasjad

${ ./bench/detail.md }
