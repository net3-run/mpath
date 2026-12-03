# Terminal multiplată, multi-canal, pentru rețele slabe

`bbb` este un terminal interactiv multiplată pentru rețele slabe și un utilitar de execuție a comenzilor într-o singură linie. Utilizează [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) pentru inițializarea planului de control SSH și pornirea automată a sesiunii remote, prin [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) încearcă simultan hole-punching UDP pe patru canale (IPv4 / IPv6 public, rețea de acoperire și LAN) și agregare TCP partajată, iar [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) asigură sincronizarea stării, transmiterea transparentă a stilului cursorului și predicția locală a tastelor.

Toate sesiunile partajează aceeași bază de porturi pentru demonul de fundal. La comutare între Wi-Fi și rețea celulară sau la o întrerupere temporară a rețelei, se reface automat hole-punching-ul și se restaurează sesiunea inițială, fără a fi necesară ieșirea din terminalul remote sau reinîncărcarea `tmux`.

## Compararea performanței

${ ./bench/overview.md }

## Instalare

Ambele capete rulează `bbb` simultan. Poate fi distribuit conform `~/.config/action` după compilarea din acest depozit, sau compilat direct local:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Utilizare

Sintaxa pentru autentificarea interactivă și comenzile într-o singură linie este identică cu `ssh`; în prezența unui TTY și a unei comenzi remote, PTY este alocat sau omit automat, conform convențiilor SSH.

```bash
# Autentificare interactivă pe terminal remote
bbb user@host

# Execuție comandă remote într-o singură linie (fără alocare PTY)
bbb user@host ls -la

# Forțare alocare PTY pentru intrare într-un program interactiv remote
bbb -t user@host tmux attach

# Conexiune directă la portul cunoscut al demonului și UUID-ul sesiunii, fără SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Repornire a demonului remote (de executat după actualizarea bbb remote)
bbb --restart user@host

# Repornire doar a demonului local
bbb --restart

# Vizualizarea stării procesului, conexiunilor și hole-punching-ului bbb local
bbb --status

# Vizualizarea simultană a stării gazdei remote (prinde un instantaneu prin SSH)
bbb --status user@host

# Ieșire lizibilă de mașină
bbb --status --json
```

Când protocolul de inițializare al clientului și al `bbb` remote nu corespund, se raportează direct neconcordanța versiunilor în faza de inițializare, fără degradare silențioasă. După actualizarea binarelor de pe ambele capete, folosiți `bbb --restart user@host` pentru a face ca demonul remote să utilizeze noua binare; repornirea va termina sesiunile în curs de execuție pe acel demon.

### Argumente de linie de comandă

- `-t`, `--tty`: forțează alocarea unui pseudo-terminal chiar și atunci când este specificată o comandă remote.
- `-T`, `--no-tty`: dezactivează alocarea pseudo-terminalului, nu poate fi folosit împreună cu `-t`.
- `-p`, `--port <PORT>`: suprascrie portul SSH remote.
- `-i`, `--identity <PATH>`: specifică calea cheii private SSH.
- `--ssh-host-key <POLICY>`: politica cheii de gazdă SSH, opțiuni: `strict`, `accept-new` (implicit), `no`.
- `--remote-bin <BIN>`: numele fișierului executabil `bbb` pornit remote prin SSH, implicit `bbb`.
- `--predict <MODE>`: predicție locală a ieșirii pe ecran, opțiuni: `always` (implicit), `adaptive`, `never`, `experimental`.
- `--ports <N>`: numărul de porturi UDP legate concurrent pe fiecare familie de adrese, interval `1..=8`, implicit `4`.
- `--tcp-only`: dezactivează UDP hole-punching, folosește direct canalul TCP partajat.
- `--timeout <SEC>`: numărul de secunde după care PTY-ul sesiunii remote este eliberat la absența oricărui heartbeat sau pachet, implicit `86400`, `0` = nu se eliberează.
- `--daemon-idle <SEC>`: numărul de secunde după care demonul iese și elimină socket-ul când numărul de sesiuni ajunge la zero, implicit `60`, `0` = rămâne rezident.
- `--sock <PATH>`: suprascrie calea socket-ului Unix pentru demonul local la nivel de utilizator.
- `--restart`: repornește demonul la nivel de utilizator; cu `[user@]host` repornește acea gazdă prin SSH, fără acest parametru repornește local.
- `--direct <ADDR>`: conexiune directă la endpoint-urile UDP/TCP ale demonului în execuție, fără SSH.
- `--uuid <HEX>`: cheie de sesiune hexazecimală pe 32 de biți, folosită împreună cu `--direct`.
- `--status`: afișează starea demonului și a sesiunilor locale; cu `[user@]host` afișează și starea remote.
- `--json`: afișează rezultatele `--status` sau `--ls` în format JSON.
- `--daemon`: pornește explicit în mod de demon de fundal cu porturi partajate.
- `--serve-session`: execută inițializarea frame-urilor `MPCTL1` prin stdin/stdout, încredințând o sesiune unică demonului la nivel de utilizator.
- `--ls`: listează sesiunile active din demonul local la nivel de utilizator.
- `--attach <ID>`: reconectează PTY-ul unei sesiuni locale active, sincronizând ecranul complet din frame-ul 0; în TTY, `Ctrl-^ d` păstrează sesiunea remote și se desparte, `Ctrl-^ .` deconectează.
- `--kill <ID>`: termină sesiunea activă cu ID-ul specificat (hexazecimal, 32 de biți).

### Vizualizarea stării

`bbb --status` citește instantaneele versionate scrise de fiecare proces în directorul de execuție, implicit `<socket 目录>/bbb-stat/<pid>.stat`, actualizate la fiecare secundă, curățate la ieșirea procesului sau la dispariția legii după 30 de secunde. Prin urmare:

- `--status` nu introduce mesaje IPC noi cu demonul, deci nu există cuplaj de versiune de protocol;
- starea poate fi citită chiar și când demonul este blocat sau înainte de recuperarea rețelei;
- dimensiunea instantaneului are o limită fixă, tabelul de căi conține maxim 32 de intrări, fără creștere liniară în funcție de numărul de căi.

Ieșirea este împărțită în trei secțiuni: `daemon` listează porturile de ascultare, numărul de sesiuni și politica de ieșire la inactivitate; `client` listează partea opusă, durata sesiunii, faza, rtt/pierderi, total trimis/primit și numărul de căi; `paths` listează pe slot tipul lane-ului, starea, rtt, pierderi, fereastra, în tranzit, total trimis/primit și adresele locale/remote. În terminal, colorare pe stare; în afara terminalului sau cu `--json`, ieșire în text simplu sau JSON.

### Recuperarea în rețea slabă

Recuperarea este activată implicit, fără configurație. Clientul consideră pierderea legii după 600 ms de tăcere și încearcă recuperarea în următoarea ordine:

1. reexecută hole-punching-ul cu cele mai recente adrese candidate cunoscute (UDP, buget 2,5 secunde);
2. conectează simultan direct la portul TCP partajat al celeilalte părți, câștigă prima conexiune reușită;
3. dacă ambele eșuează, reinitalizare prin SSH: pornește `--serve-session` remote, schimbă fișierele de hole-punching cele mai recente ale ambelor părți, serverul reface hole-punching-ul către noua adresă a clientului, iar noua legătură este adăugată dinamic în aceeași sesiune mpath (uuid rămâne neschimbat, PTY-ul remote și starea fluxului sunt păstrate).

Criteriul pierderii legii sunt mesajele primite de client. Pentru a evita falsa detectare a sesiunilor inactive, demonul transmite forțat la fiecare secundă un sincron de stare (PTY) sau un heartbeat de 2 octeți (exec) în stare de inactivitate și răspunde imediat la fiecare heartbeat al clientului; recuperarea pornește doar când tăcerea este bidirecțională. Pasul 3 folosește conexiunea TCP de ieșire SSH pentru a renegocia adresele candidate, `CreateSession` de pe server este idempotent pentru același uuid, se reface doar hole-punching-ul, fără reconstruirea sesiunii. Bugetul total pentru o singură recuperare este de 60 de secunde, după eșec se încearcă cu backoff de 2/3/5/8/10 secunde.

Când sesiunea de pe server nu mai există (de exemplu, `--timeout` remote a expirat sau demonul a fost repornit), reinitalizarea va crea o sesiune nouă, `conv_id`-ul vechii legături nu mai corespunde, recuperarea eșuează; în acest caz, folosiți `bbb --restart user@host` pentru curățare, apoi reconectați.

Comutatoare de diagnosticare (nu trebuie setate în utilizare normală): `BBB_ROAM_TEST_SEC=<secunde>` forțează o recuperare la secunda respectivă din sesiune; `BBB_ROAM_TEST_SSH_ONLY=1` sare peste primele două pași și folosește doar reinitalizarea prin SSH.

### Demon și securitate

- După normalizarea directorului de socket-uri, se verifică proprietarul și permisiunile `0700`; socket-ul însuși are permisiunea `0600`.
- Înainte de primul pachet, clienții cu UID diferit sunt interceptați prin `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Demonul preia doar socket-urile vechi ale căror cale corespunde exact cu `--sock` din linia de comandă și la care cealaltă parte a ieșit sau nu mai răspunde.
- Pe Linux se folosește `pidfd_open` + `pidfd_send_signal`; pe alte sisteme Unix, identitatea este re-verificată în fundal, eliminând TOCTOU cauzat de reutilizarea PID-ului.
- Intrarea PTY, stdin-ul exec (Unix) și coada de ieșire a demonului au toate o limită de backpressure de 4 MiB, pentru a evita blocajele sau supraîncărcarea sistemului.

## Detalii evaluare a performanței

${ ./bench/detail.md }
