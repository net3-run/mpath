# Platformuafhængig flervejs svagt-netværksterminal

`bbb` er en platformuafhængig interaktiv svagt-netværksterminal og enkeltlinjekommandoværktøj. Den bruger [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) til at gennemføre SSH-styringsplanopstart og automatisk trække fjerne sessioner i gang, forsøger via [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) samtidigt offentligt IPv4 / IPv6, overlay-netværk og LANs fire kanaler for UDP-huller og delt TCP-aggregering, mens [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) leverer status-synkronisering, gennemgang af markørstil og lokal tasteforudsigelse.

Alle sessioner deler samme baggrundsdæmons portpulje. Ved skift mellem Wi-Fi og mobilnetværk eller midlertidig netværksafbrydelse genbores huller automatisk og den oprindelige session gendannes, uden at skulle afslutte fjernterminalen eller genindlæse `tmux`.

## Ydelsessammenligning

${ ./bench/overview.md }

## Installation

Kør `bbb` på begge ender samtidigt. Kan bygges i dette repo og herefter distribueres efter `~/.config/action`-konfiguration, eller direkte kompiles lokalt:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Brug

Interaktiv logind og enkeltlinjekommandoers syntaks er identisk med `ssh`; ved TTY og fjerne kommandoer allokeres eller springes PTY over automatisk efter SSH-konventioner.

```bash
# Interaktiv logind til fjernterminal
bbb user@host

# Fjern enkeltlinjekommando (uden PTY-allocation)
bbb user@host ls -la

# Tving PTY-allocation for at indtræde i fjernt interaktivt program
bbb -t user@host tmux attach

# Direkte forbindelse til kendt dæmonport og session UUID uden SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Genstart fjern dæmon (udføres efter opgradering af fjernt bbb)
bbb --restart user@host

# Genstart kun lokal dæmon
bbb --restart

# Vis lokale bbb-processer, forbindelser og huller-status
bbb --status

# Vis samtidig fjer værtstatus (træk en enkelt snapshot via SSH)
bbb --status user@host

# Maskinelæsbar output
bbb --status --json
```

Når klient og fjern `bbb` har uens opstartprotokol, rapporteres versionsmismas i opstartsfasen direkte uden stille nedgradering. Efter opgradering af begge enders binarier, brug `bbb --restart user@host` til at få fjern dæmon til at skifte til det nye binarie; genstart vil afslutte sessioner der kører på den pågældende dæmon.

### Kommandolinjeparametre

- `-t`, `--tty`: Tvinger allokering af pseudoterminal selv når en fjern kommando er angivet.
- `-T`, `--no-tty`: Deaktiverer pseudoterminal-allocation, kan ikke kombineres med `-t`.
- `-p`, `--port <PORT>`: Overskriv fjern SSH-port.
- `-i`, `--identity <PATH>`: Angiv SSH privatnøglesti.
- `--ssh-host-key <POLICY>`: SSH vært-nøglepolitik, valgmuligheder: `strict`, `accept-new` (standard), `no`.
- `--remote-bin <BIN>`: Filnavn på den `bbb`-binarie som fjern trækker via SSH, standard er `bbb`.
- `--predict <MODE>`: Lokal echo-forudsigelse, valgmuligheder: `always` (standard), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Antal UDP-porte der bindes parallelt pr. adressefamilie, interval `1..=8`, standard `4`.
- `--tcp-only`: Deaktiverer UDP-huller, bruger direkte delt TCP-kanal.
- `--timeout <SEC>`: Antal sekunder efter nulpuls og nuldata kontakt før fjern sessions PTY genindsamles, standard `86400`, `0` genindsamler ikke.
- `--daemon-idle <SEC>`: Antal sekunder efter at sessionstal er nul før dæmon afslutter og fjerner sockets, standard `60`, `0` kører konstant.
- `--sock <PATH>`: Overskriv lokal bruger-niveaus dæmons Unix socket sti.
- `--restart`: Genstarter bruger-niveaus dæmon; med `[user@]host` genstartes via SSH på angivne vært, uden genstartes lokal.
- `--direct <ADDR>`: Direkte forbindelse til kører dæmons UDP/TCP endepunkt uden SSH.
- `--uuid <HEX>`: 32-biters hex session-nøgle der bruges sammen med `--direct`.
- `--status`: Viser lokal dæmon og sessionstatus; med `[user@]host` viser også fjernstatus.
- `--json`: Outputter resultatet af `--status` eller `--ls` som JSON.
- `--daemon`: Starter eksplicit i baggrundsdæmon med delt portpulje-tilstand.
- `--serve-session`: Udfører `MPCTL1`-rammeopstart via standard input/output, overdrager enkelt session til bruger-niveaus dæmon.
- `--ls`: Lister overlevende sessioner i lokal bruger-niveaus dæmon.
- `--attach <ID>`: Tilslutter igen til lokal overlevende sessions PTY og synkroniserer skærmen fra ramme 0 i fuld skærm; i TTY kan `Ctrl-^ d` bevare fjern session og adskille, `Ctrl-^ .` afbryder.
- `--kill <ID>`: Afslutter den overlevende session med angivet 32-biters hex session ID.

### Statusvisning

`bbb --status` læser de versionerede snapshots som hver proces skriver i kørekatalget, standard `<socket 目录>/bbb-stat/<pid>.stat`, opdateres hvert sekund, ryddes når processen afslutter eller har været uforbindelig i 30 sekunder. Derfor:

- `--status` har ingen nye IPC-beskeder til dæmonen, og der er derfor ingen protokolversionskoplelse;
- Status kan læses selv når dæmonen er hængende eller før netværksgendannelse;
- Snapshot-størrelsen har en fast øvre grænse, stitabelen maksimalt 32 poster, og vokser ikke lineært med antallet af stier.

Output er opdelt i tre sektioner: `daemon` lister lytteporte, sessionstal og idle-udgangspolitik; `client` lister modpart, session varighed, fase, rtt/tab, kumulative ind/ud og antal stier; `paths` lister pr. slot lane-type, status, rtt, tab, vindue, i-transit, kumulative ind/ud og lokal/fjern adresse. I terminal farvekodes pr. status, i ikke-terminal eller med `--json` outputtes ren tekst eller JSON.

### Svagt-netværksgendannelse

Gendannelse er aktiveret som standard, ingen konfiguration nødvendig. Klient stille 600 ms betragtes som tabt, og gendannes i følgende rækkefølge:

1. Genbore huller ved den seneste kendte kandidatadresse (UDP, 2,5 sek budget);
2. Samtidig direkte forbindelse til modpartens delte TCP-port, den første der lykkes vinder;
3. Ved begge fiasko genopstart via SSH: start fjern `--serve-session`, udveksl begge parts seneste huller-arv, fjernserver borer huller mod klientens nye adresse, og den nye forbindelse tilføjes varmt til samme mpath session (uuid uændret, fjern PTY og strømstatus bevares).

Kriteriet for at bestemme tabt forbinding er beskeder modtaget af klient. For at undgå misopfattelse af idle sessioner, sender dæmonen tvungent status-synkronisering (PTY) eller 2 bytes puls (exec) hvert sekund når idle, og besvarer straks hver klientpuls; kun ved ægte tovejs stilhed indtrædes gendannelse. Trin 3 er afhængig af SSHs almindelige udgående TCP til forhandling af kandidatadresser, serveren er idempotent for samme uuids `CreateSession`, genborer kun huller, bygger ikke session igen. Samlet budget for enkelt gendannelse er 60 sekunder, ved fiasko retry med 2/3/5/8/10 sek backoff.

Når serverens session allerede ikke eksisterer (f.eks. fjern `--timeout` udløbet eller dæmon genstart), vil genopstarten skabe en ny session, den gamle stis `conv_id` matcher ikke længere, gendannelse fiasko; brug `bbb --restart user@host` til at rydde og forbinde igen.

Diagnostiske skifter (sættes ikke ved normal brug): `BBB_ROAM_TEST_SEC=<sek>` tvinger en gendannelse når session når angivne sek; `BBB_ROAM_TEST_SSH_ONLY=1` springer de første to trin over, kun SSH genopstart.

### Dæmon og sikkerhed

- Soketkatalog normaliseres og valideres for ejer og `0700` rettigheder, selve soketet er `0600`.
- Første paket blokeres for andre UID klienter via `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Dæmonen overtager kun kommandolinje `--sock` og egen stis eksakte match, og modpartens allerede afsluttede eller ikke-svarende gamle soket.
- Linux bruger `pidfd_open` + `pidfd_send_signal`, andre Unix genverificerer identitet i baggrund, eliminerer TOCTOU fra PID-genbrug.
- PTY-input, exec stdin (Unix) og dæmonens output-kø har alle 4 MiB backpressure-øvre grænse, undgår blokering eller overbelastning af hele maskinen.

## Ydelsesbenchmark – detaljer

${ ./bench/detail.md }
