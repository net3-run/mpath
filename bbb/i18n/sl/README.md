# Pripadljiv večkanalni terminal za omrežja z omejeno povezavo

`bbb` je pripadljiv terminal za interaktivno uporabo in izvajanje enovrstičnih ukazov v omrežjih z omejeno povezavo. Z [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) zaključi začetni postopek SSH upravljalne ploskve in samodejno vzpostavi oddaljeno sejo, prek [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) hkrati poskusi štiri kanale UDP odpiranja – javni IPv4 / IPv6, prekrivajoče omrežje in LAN – ter skupni TCP agregat, [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) pa zagotavlja sinhronizacijo stanja, prenos sloga kazalca in lokalno napoved tipkanja.

Vse seje delijo isti portov bazen ozadnega postrežnika. Po preklopu med Wi-Fi in celijskim omrežjem ali začasni izgubi povezave se kanali samodejno ponovno odprejo in izvirna seja se povrne, brez zapiranja oddaljenega terminala ali ponovnega nalaganja `tmux`.

## Primerjava zmogljivosti

${ ./bench/overview.md }

## Namestitev

Na obeh koncah hkrati zaženite `bbb`. Po gradnji v tem skladišču lahko razdelitev uredite po `~/.config/action` ali pa prevarete neposredno lokalno:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Uporaba

Sintaksa za interaktivno prijavo in enovrstične ukaze je enaka kot pri `ssh`; ko se sreča TTY in oddaljen ukaz, se PTY po SSH dogovoru samodejno dodeli ali preskoči.

```bash
# Interaktivna prijava v oddaljeni terminal
bbb user@host

# Izvedba enovrstičnega oddaljenega ukaza (brez dodelitve PTY)
bbb user@host ls -la

# Prisiljena dodelitev PTY za vstop v oddaljen interaktivni program
bbb -t user@host tmux attach

# Neposredna povezava z znanim portom postrežnika in UUID seje, brez SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Ponovni zagon oddaljenega postrežnika (izvedite po nadgradji oddaljenega bbb)
bbb --restart user@host

# Ponovni zagon le lokalnega postrežnika
bbb --restart

# Ogled procesov, povezav in stanja odpiranja kanalov lokalnega bbb
bbb --status

# Hkrati ogled stanja oddaljenega gostita (ena posodka prek SSH)
bbb --status user@host

# Izpis, ki ga razume stroj
bbb --status --json
```

Če se začetni protokol med klijentom in oddaljenim `bbb` ne ujemata, se v fazi začetnega postopka neposredno prijavi neuskladitev verzij, brez tihega zmanjševanja. Po nadgradji obeh binarnih datotek uporabite `bbb --restart user@host`, da oddaljeni postrežnik preklopi na novo binarno datoteko; ponovni zagon bo končal seje, ki se trenutno izvajajo na tem postrežniku.

### Upravnijski parametri

- `-t`, `--tty`: Čeprav je določen oddaljen ukaz, prisilno dodeli psevdo-terminal.
- `-T`, `--no-tty`: Onemogoči dodelitev psevdo-terminala, ni združljiv z `-t`.
- `-p`, `--port <PORT>`: Ponastavi oddaljeni SSH port.
- `-i`, `--identity <PATH>`: Določi pot do SSH zasebnega ključa.
- `--ssh-host-key <POLICY>`: Strategija gostiteljskega SSH ključa, na voljo: `strict`, `accept-new` (privzeto), `no`.
- `--remote-bin <BIN>`: Ime izvedljive datoteke `bbb`, ki jo oddaljeni konec zažene prek SSH, privzeto `bbb`.
- `--predict <MODE>`: Lokalna napoved odmeva, na voljo: `always` (privzeto), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Število hkratno veznih UDP portov na družino naslovov, obseg `1..=8`, privzeto `4`.
- `--tcp-only`: Onemogoči UDP odpiranje kanala, uporabi neposredno skupni TCP kanal.
- `--timeout <SEC>`: Število sekund, po katerih se oddaljeni PTY seje povrne, ko ni niti srčnega utripa niti podatkovnih paketov, privzeto `86400`, `0` pomeni brez povratka.
- `--daemon-idle <SEC>`: Število sekund, po katerih postrežnik odstopi in odstrani tuljave, ko število sej pade na nič, privzeto `60`, `0` pomeni stalno delovanje.
- `--sock <PATH>`: Ponastavi pot do UNIX tuljave uporabniškega postrežnika.
- `--restart`: Ponovno zaženi uporabniški postrežnik; z `[user@]host` prek SSH ponovno zaženi na tem gostitu, brez tega pa lokalno.
- `--direct <ADDR>`: Brez SSH, neposredno poveži UDP/TCP končno točko delujočega postrežnika.
- `--uuid <HEX>`: 32-heksadecimalni ključ seje, za uporabo s `--direct`.
- `--status`: Izpiše stanje lokalnega postrežnika in sej; z `[user@]host` izpiše tudi oddaljeno stanje.
- `--json`: Rezultat `--status` ali `--ls` izpiše v JSON.
- `--daemon`: Eksplicitno zaženi v načinu ozadnjega postrežnika s skupnimi portovi.
- `--serve-session`: Prek standardnega vnosa/izhoda izvede začetni postopek okvirjev `MPCTL1` in preusmeri enojno sejo v uporabniški postrežnik.
- `--ls`: Seznam živih sej v lokalnem uporabniškem postrežniku.
- `--attach <ID>`: Ponovno se poveži z živim PTY seje na lokalnem sistemu in sinhronizira celozaslonsko sliko od okvirja 0; v TTY lahko `Ctrl-^ d` ohrani oddaljeno sejo in loči, `Ctrl-^ .` pa prekine povezavo.
- `--kill <ID>`: Konča določeno živo sejo s 32-heksadecimalnim ID seje.

### Ogled stanja

`bbb --status` prebere verzionirano posodkovino, ki jo vsak proces zapiše v delovno mapo, privzeto `<socket 目录>/bbb-stat/<pid>.stat`, osveži vsako sekundo, po izhodu procesa ali 30-sekundni izgubi povezave se posnetek počisti. Zato:

- Med `--status` in postrežnikom ni novih IPC sporočil, zato ni vezanja protokolskih verzij;
- Stanje je še vedno lahko brati, medtem ko postrežnik deluje vrtično ali pred povrnitvijo omrežja;
- Velikost posnetka ima fiksno omejitev, tabela poti vsebuje največ 32 vnosov in ne raste linearno s številom poti.

Izpis je razdeljen v tri dele: `daemon` navede poslušajoče porte, število sej in strategijo izhoda ob praznosti; `client` navede nasprotno stran, trajanje seje, fazo, rtt/izgube, skupne pošiljke in prevzeme ter število poti; `paths` po slotu navede vrsto pasu, stanje, rtt, izgube, okno, pakete v tranzitu, skupne pošiljke in prevzeme ter lokalni/nasprotni naslov. V terminalu barva po stanju, v ne-terminalu ali z `--json` izpiše raven tekst ali JSON.

### Obnavljanje pri šibkih omrežjih

Obnavljanje je privzeto omogočeno, brez dodatne nastavitve. Klijent po 600 ms molka razloži izgubo povezave in obnovi v naslednjem zaporedju:

1. Ponovno odpri kanal z zadnjim znanim kandidatskim naslovom (UDP, proračun 2,5 s);
2. Hkrati se neposredno poveži s skupnim TCP portom nasprotne strani, prvi uspešni zmaguje;
3. Če oba ne uspesta, ponovno izvedite začetni postopek prek SSH: zaženite oddaljeni `--serve-session`, zamenjajte najnovejša arhive odpiranja kanalov obeh strani, strežnik na novem naslovu klijenta ponovno odpre kanal in nov kanal vtopli v isto mpath sejo (uuid se ne spreminja, oddaljeni PTY in tokovno stanje ostanejo ohranjena).

Osnova za zaznavo izgube povezave so paketi, ki jih premeče klijent. Da se prazna seja napačno ne zazna kot izguba, postrežnik v počitni fazi vsako sekundo prisilno pošlje enkratno sinhronizacijo stanja (PTY) ali 2-bytni srčni utrip (exec) in takoj odzove na vsak srčni utrip klijenta; le ob pravi dvosmerni tišini se sproži obnavljanje. Tretji korak upošteva navadno izhodno TCP povezavo SSH za ponovno pogajanje o kandidatskih naslovih; strežniški klic `CreateSession` za isti uuid je idempotenten – ponovno odpre kanal, ne pa da gradi novo sejo. Skupna proračunska omejitev za eno obnavljanje znaša 60 s, ob neuspehu se ponovi z odstopom 2/3/5/8/10 s.

Če strežniška seja ne obstaja več (npr. oddaljeni `--timeout` je potekel ali se je postrežnik ponovno zaženil), ponovni začetni postopek ustvari novo sejo, `conv_id` stare povezave se ne ujema več in obnavljanje ne uspe; v tem primeru uporabite `bbb --restart user@host` za čiščenje in ponovno povezavo.

Diagnostični stikala (ne nastavljajte v navadni uporabi): `BBB_ROAM_TEST_SEC=<sekunde>` ob dosegu določene sekunde v seji prisili eno obnavljanje; `BBB_ROAM_TEST_SSH_ONLY=1` preskoči prva dva koraka in uporabi le ponovni začetni postopek prek SSH.

### Postrežnik in varnost

- Po normalizaciji mape tuljave se preveri lastništvo in pravice `0700`, tuljava sama ima pravice `0600`.
- Pred prvim paketom po `SO_PEERCRED` (Linux) / `getpeereid` (macOS) blokira klijente z drugim UID.
- Postrežnik prevzame le stare tuljave, ki točno ujemanjo z ukazno vrstico `--sock` in svojo potjo, ter kjer je nasprotna stran že odšla ali ne odgovarja.
- Linux uporablja `pidfd_open` + `pidfd_send_signal`, ostali Unix v ozadju ponovno preverijo identiteto, s čimerazveljavljijo TOCTOU zaradi ponovne uporabe PID.
- PTY vnos, exec stdin (Unix) in izhodna vrsta postrežnika imajo omejitev povratnega pritiska 4 MiB, da preprečijo zastoje ali obremenitev celotnega sistema.

## Podroben zmogljivostni pregled

${ ./bench/detail.md }
