# Kryssplattformsterminal med multiple kanaler for ustabile nettverk

`bbb` er en kryssplattformsterminal for ustabile nettverk som også kan kjøre enkeltlinjekommandoer. Den bruker [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) til å fullføre SSH-kontrollplanebootstrapping og automatisk starte fjerne sesjoner, via [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) som samtidig forsøker UDP-hullboring over fire kanaler (offentlig IPv4 / IPv6, overlay-nettverk og LAN) og delt TCP-aggregering, mens [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) leverer statusynkronisering, gjennomsiktig pekerstiling og lokal tastforutsigelse.

Alle sesjoner deler samme portpool for bakgrunnsdaemonen. Ved skifte mellom Wi-Fi og mobilnett, eller ved midlertidig nettverkssvikt, hullborer den automatisk på nytt og gjenoppretter den opprinnelige sesjonen uten å måtte avslutte den fjerne terminalen eller laste om `tmux`.

## Ytelsesjammenligning

${ ./bench/overview.md }

## Installasjon

Kjør `bbb` på begge ender samtidig. Du kan bygge fra dette repoet og distribuere etter `~/.config/action`, eller kompilere lokalt direkte:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Bruk

Syntaxen for interaktiv innlogging og enkeltlinjekommandoer er den samme som for `ssh`; ved TTY og fjerne kommandoer tildeles PTY automatisk eller hoppes over i henhold til SSH-konvensjoner.

```bash
# Interaktiv innlogging til fjernterminal
bbb user@host

# Kjøre fjernkommando i én linje (uten PTY-tildeling)
bbb user@host ls -la

# Tving PTY-tildeling for å starte fjerninteraktivt program
bbb -t user@host tmux attach

# Direkte tilkobling til kjent daemonport og sesjons-UUID uten SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Omstart av fjerndamen (kjør etter oppgradering av fjerne bbb)
bbb --restart user@host

# Omstart av kun lokal daemon
bbb --restart

# Vis lokal bbb-prosess, tilkoblinger og hullboringsstatus
bbb --status

# Vis samtidig status for vertsmaskin (hent et øyeblikksbilde via SSH)
bbb --status user@host

# Maskinlesbar utdata
bbb --status --json
```

Når bootstrapping-protokollen mellom klienten og den fjerne `bbb` ikke samsvarer, rapporteres versjonsmismatch direkte under bootstrapping-fasen; det skjer ingen stille nedgradering. Etter at binærene på begge ender er oppgradert, bruk `bbb --restart user@host` for å la fjerndamen bytte til det nye binæret; omstarten vil avslutte kjørerendes sesjoner på den damenen.

### Kommandolinjeparametre

- `-t`, `--tty`: Tving PTY-tildeling selv når en fjernkommando er angitt.
- `-T`, `--no-tty`: Deaktiver PTY-tildeling, kan ikke kombineres med `-t`.
- `-p`, `--port <PORT>`: Overskriv fjerne SSH-port.
- `-i`, `--identity <PATH>`: Angi sti til SSH privatnøkkel.
- `--ssh-host-key <POLICY>`: SSH-vertsnøkkelstrategi, alternativ: `strict`, `accept-new` (standard), `no`.
- `--remote-bin <BIN>`: Filnavn på `bbb`-kjørbar som startes via SSH på fjerne enden, standard `bbb`.
- `--predict <MODE>`: Lokal ekkoforutsigelse, alternativ: `always` (standard), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Antall UDP-porter bundet parallelt per adressefamilie, område `1..=8`, standard `4`.
- `--tcp-only`: Deaktiver UDP-hullboring, bruk delt TCP-kanal direkte.
- `--timeout <SEC>`: Antall sekunder med null hjerteslag og null pakker før fjerne sesjons PTY gjenvinnes, standard `86400`, `0` betyr ingen gjenvinning.
- `--daemon-idle <SEC>`: Antall sekunder før daemonen avsluttes og sokkelen fjernes når sesjonsantallet når null, standard `60`, `0` betyr permanent.
- `--sock <PATH>`: Overskriv Unix-sokkelsti for lokal brukernivå-damen.
- `--restart`: Omstart brukernivå-damen; med `[user@]host` omstartes vertsmaskinen via SSH, ellers omstartes lokal maskin.
- `--direct <ADDR>`: Direkte tilkobling til UDP/TCP-endepunkt for kjørerendes daemon uten SSH.
- `--uuid <HEX>`: 32-sifret helseksadesimal sesjonsnøkkel, brukt sammen med `--direct`.
- `--status`: Skriv ut lokal damen- og sesjonsstatus; med `[user@]host` skrives også fjerne status.
- `--json`: Skriv ut resultatet av `--status` eller `--ls` i JSON.
- `--daemon`: Start eksplisitt i bakgrunnsmodus med delt portpool-damen.
- `--serve-session`: Utfør `MPCTL1`-ramplegging via standard inndata/utdata, og overlever én sesjon til brukernivå-damen.
- `--ls`: List aktive sesjoner i lokal brukernivå-damen.
- `--attach <ID>`: Koble på nytt til PTY-en for en aktiv lokal sesjon og synkroniser hele skjermen fra ramme 0; i TTY kan du bruke `Ctrl-^ d` for å beholde fjerne sesjon og koble fra, `Ctrl-^ .` for å koble helt fra.
- `--kill <ID>`: Avslutt aktiv sesjon med spesifisert 32-sifret helseksadesimal sesjons-ID.

### Statusvisning

`bbb --status` leser versjonerte øyeblikksbilder skrevet av hver prosess i kjørekatalogen, standard `<socket 目录>/bbb-stat/<pid>.stat`, oppdatert hvert sekund, ryddet når prosessen avsluttes eller har vært uten kontakt i 30 sekunder. Dermed:

- Det er ingen nye IPC-meldinger mellom `--status` og damenen, og dermed ingen protokollversjonskople;
- Status kan leses selv når damenen er hengt, eller før nettverket er gjenopprettet;
- Øyeblikksbildet har en fast størrelsesgrense; stitabellen har maksimalt 32 oppføringer og vokser ikke lineært med antall stier.

Utdataet deles i tre seksjoner: `daemon` lister lytteport, sesjonsantall og inaktiv avslutningsstrategi; `client` lister motsiden, sesjonsvarighet, fase, rtt/pakktap, kumulativt sendt/mottatt og antall stier; `paths` lister per slot linjetype, status, rtt, pakktap, vindu, inngående, kumulativt sendt/mottatt og lokal/motsatt adresse. I terminal fargeskodes utdata etter status; i ikke-terminal eller med `--json` skrives ren tekst eller JSON.

### Gjenoppretting ved ustabile nettverk

Gjenoppretting er standard aktiv, ingen konfigurasjon nødvendig. Klienten anses som frakoblet etter 600 ms stillhet og gjenoppretter i følgende rekkefølge:

1. Hullbore på nytt med det siste kjente kandidaddresset (UDP, 2,5 sekunders budsjett);
2. Samtidig koble direkte til motsidens delt TCP-port, den første som lykkes vinner;
3. Ved at begge feiler, bootstrapp på nytt via SSH: start fjerne `--serve-session`, utveksle begge parts nyeste hullboringprofiler, serveren hullborer til klientens nye adresse og den nye linken legges varmt inn i samme mpath-sesjon (uuid uendret, fjerne PTY og strømstatus bevart).

Avgjørelsen om frakobling baseres på meldinger mottatt av klienten. For å unngå at inaktive sesjoner feilaktig anses som frakoblet, sender damenen tvunget én statusynkronisering (PTY) eller 2-bytes hjerteslag (exec) hvert sekund når den er inaktiv, og svarer umiddelbart på hvert hjerteslag fra klienten; kun ved ekte to-veis stillhet aktiveres gjenoppretting. Trinn 3 bruker den vanlige utgående SSH-TCP-kanalen til å forhandle om nye kandidaddresser; serveren er idempotent for `CreateSession` med samme uuid, og hullborer kun på nytt uten å bygge om sesjonen. Totalt budsjett for én gjenoppretting er 60 sekunder, ved feil backoff med intervaller på 2/3/5/8/10 sekunder.

Når serverens sesjon ikke lenger eksisterer (f.eks. fjerne `--timeout` har utløpt eller damenen er omstartet), vil ny bootstrapping opprette en ny sesjon, og `conv_id` fra den gamle linken samsvarer ikke lenger, slik at gjenopretting mislykkes; i dette tilfellet bruk `bbb --restart user@host` for å rydde og koble på nytt.

Diagnostikkvalg (ikke sette under normal bruk): `BBB_ROAM_TEST_SEC=<sekunder>` tvinger én gjenoppretting når sesjonen når angitte sekantall; `BBB_ROAM_TEST_SSH_ONLY=1` hopper over de to første trinnene og bruker kun SSH-ombootstrapping.

### Daemon og sikkerhet

- Sokkeldirektoriet normaliseres, og eierskap samt `0700`-rettigheter verifiseres; sokkelen selv er `0600`.
- Før første pakke blokkeres klienter med annen UID via `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Damenen overtar kun foreldede sokkler der kommandolinjens `--sock` samsvarer nøyaktig med sin egen sti, og motsiden er avsluttet eller ikke svarer.
- Linux bruker `pidfd_open` + `pidfd_send_signal`, andre Unix-operativsystemer reautentifiserer i bakgrunnen, noe som eliminerer TOCTOU-problemet ved PID-omlagring.
- PTY-inndata, exec-stdin (Unix) og damenens utdatokø har alle en 4 MiB backpressure-grense for å unngå blokkering eller overbelastning av hele maskinen.

## Ytelsestest i detalj

${ ./bench/detail.md }
