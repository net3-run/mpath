# Cross-platform multipath terminal voor zwakke netwerken

`bbb` is een cross-platform interactieve terminal en single-line commando-uitvoeringshulpmiddel voor zwakke netwerken. Het gebruikt [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) voor de SSH control-plane-bootstrap en start automatisch de remote-sessie op, probeert via [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) gelijktijdig UDP hole-punching via vier kanalen (openbaar IPv4 / IPv6, overlay- en LAN-netwerk) en gedeelde TCP-aggregatie, en [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) zorgt voor statussynchronisatie, doorgeven van de cursorstijl en lokale toetsaanslagvoorspelling.

Alle sessies delen dezelfde achtergrond-daemon-portpoel. Na het wisselen van Wi-Fi en mobiel netwerk of bij een tijdelijke verbindingstoring wordt automatisch opnieuw UDP hole-punching uitgevoerd en wordt de oorspronkelijke sessie hersteld, zonder de remote-terminal te verlaten of `tmux` opnieuw te laden.

## Presteringvergelijking

${ ./bench/overview.md }

## Installatie

Voer `bbb` gelijktijdig op beide kanten uit. Bouw in deze repository en configureer de distributie via `~/.config/action`, of compileer lokaal rechtstreeks:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Gebruik

De syntaxis voor interactieve inlog en single-line commando's is identiek aan die van `ssh`; bij TTY en remote commando's wordt een PTY automatisch toegewezen of overgesprongen volgens de SSH-conventie.

```bash
# Interactieve inlog in de remote-terminal
bbb user@host

# Remote single-line commando-uitvoering (geen PTY-toewijzing)
bbb user@host ls -la

# Gecforceerde PTY-toewijzing om een remote interactief programma te starten
bbb -t user@host tmux attach

# Direct verbinding met bekende daemon-poort en sessie-UUID (zonder SSH)
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Remote daemon herstarten (uitvoeren na upgrade van remote bbb)
bbb --restart user@host

# Alleen de lokale daemon herstarten
bbb --restart

# Lokale bbb-processen, verbindingen en hole-punching-status weergeven
bbb --status

# Remote hoststatus tegelijk weergeven (éénmalige snapshot via SSH ophalen)
bbb --status user@host

# Machineleesbare output
bbb --status --json
```

Wanneer de bootstrap-protocol van de client en de remote `bbb` niet overeenkomen, wordt tijdens de bootstrap-fase direct een versiemismatch gemeld; er vindt geen stille degradatie plaats. Na het upgraden van de binaire op beide kanten, gebruik `bbb --restart user@host` om de remote daemon over te laten schakelen naar de nieuwe binaire; de herstart beëindigt alle lopende sessies op die daemon.

### Commandoregelargumenten

- `-t`, `--tty`: Gecforceerde PTY-toewijzing, zelfs wanneer een remote commando is opgegeven.
- `-T`, `--no-tty`: PTY-toewijzing uitgeschakeld, niet combineerbaar met `-t`.
- `-p`, `--port <PORT>`: Overschrijft de remote SSH-poort.
- `-i`, `--identity <PATH>`: Geeft het pad naar de SSH-privaatsleutel op.
- `--ssh-host-key <POLICY>`: SSH hostkey-strategie, opties: `strict`, `accept-new` (standaard), `no`.
- `--remote-bin <BIN>`: Bestandsnaam van het `bbb`-uitvoerbaar dat via SSH op de remote-machine wordt gestart, standaard `bbb`.
- `--predict <MODE>`: Lokale echo-voorspelling, opties: `always` (standaard), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Aantal parallel gebonden UDP-poorten per adresfamilie, bereik `1..=8`, standaard `4`.
- `--tcp-only`: UDP hole-punching uitgeschakeld, gebruik rechtstreeks de gedeelde TCP-kanaal.
- `--timeout <SEC>`: Aantal seconden na nul heartbeats en nul datapakketten voordat de PTY van de remote-sessie wordt ingetrokken, standaard `86400`, `0` betekent geen intrekking.
- `--daemon-idle <SEC>`: Aantal seconden na het verlagen van het sessie-aantal tot nul voordat de daemon afsluit en de sockets verwijdert, standaard `60`, `0` betekent permanent.
- `--sock <PATH>`: Overschrijft het pad naar de Unix-socket van de lokale user-daemon.
- `--restart`: Herstart de user-daemon; met `[user@]host` herstart de daemon op die host via SSH, zonder argument herstart de lokale daemon.
- `--direct <ADDR>`: Zonder SSH, direct verbinden met de UDP/TCP-endpoints van een lopende daemon.
- `--uuid <HEX>`: De 32-hexadecimale sessie-sleutel die samen met `--direct` wordt gebruikt.
- `--status`: Geeft de status van de lokale daemon en sessies weer; met `[user@]host` ook de remote status.
- `--json`: Geeft het resultaat van `--status` of `--ls` in JSON- formaat.
- `--daemon`: Start expliciet in de achtergrond gedeelde-poort daemon-modus.
- `--serve-session`: Voert de `MPCTL1` frame-bootstrap uit via stdin/stdout en toevertrouwt een enkele sessie aan de user-daemon.
- `--ls`: Geeft de actieve sessies in de lokale user-daemon weer.
- `--attach <ID>`: Herkoppelt de PTY van een actieve lokale sessie en synchroniseert het volledige scherm vanaf frame 0; in een TTY kan `Ctrl-^ d` de remote-sessie behouden en loskoppelen, `Ctrl-^ .` verbreekt de verbinding.
- `--kill <ID>`: Beëindigt de actieve sessie met het opgegeven 32-hexadecimale sessie-ID.

### Statusweergave

`bbb --status` leest de geversioneerde snapshots die elk proces in de runtime-directory schrijft, standaard `<socket 目录>/bbb-stat/<pid>.stat`, elke seconde vernieuwd en opgeruimd nadat het proces is afgesloten of 30 seconden onbereikbaar is geweest. Daarom:

- Er is geen nieuwe IPC-berichtuitwisseling tussen `--status` en de daemon, en dus geen protocolversie-koppeling;
- Status blijft leesbaar bij een vastgelopen daemon of tot de netwerkverbinding is hersteld;
- De snapshotgrootte heeft een vaste limiet, de padentabel heeft maximaal 32 vermeldingen, geen lineaire groei met het aantal paden.

De output is in drie secties opgedeeld: `daemon` toont de luisterende poorten, aantal sessies en idle-uit-strategie; `client` toont de tegenpartij, sessieduur, fase, rtt/verlies, cumulatief verstuurd/ontvangen en aantal paden; `paths` toont per slot het lane-type, status, rtt, verlies, venster, in transit, cumulatief verstuurd/ontvangen en lokale/remote adressen. In een terminal wordt per status gekleurd weergegeven; buiten een terminal of met `--json` wordt platte tekst of JSON gegenereerd.

### Herstel bij zwakke netwerken

Herstel is standaard ingeschakeld, geen configuratie nodig. Als de client 600 ms stilvalt, wordt verlies van contact gedetecteerd en hersteld volgens de volgende volgorde:

1. Opnieuw UDP hole-punching met het meest recente bekende kandidaat-adres (UDP, 2,5 s budget);
2. Gelijktijdig direct verbinding met de gedeelde TCP-poort van de tegenpartij, de eerste die slaagt wint;
3. Bij mislukking van beide, opnieuw via SSH bootstrap: start remote `--serve-session`, wissel de nieuwste hole-punching profielen van beide kanten uit, de server voert hole-punching uit naar het nieuwe adres van de client, en het nieuwe pad wordt warm toegevoegd aan dezelfde mpath-sessie (UUID ongewijzigd, remote PTY en streamstatus behouden).

Het criterium voor het vaststellen van verlies van contact zijn de berichten die de client ontvangt. Om misclassificatie van inactieve sessies te voorkomen, zendt de daemon in ruststand elke seconde een status-synchronisatie (PTY) of een 2-byte heartbeat (exec) en reageert onmiddellijk op elke heartbeat van de client; herstel wordt alleen ingeleid wanneer er daadwerkelijk geen bidirectionele communicatie is. Stap 3 gebruikt de gewone outgoing TCP-verbinding via SSH om kandidaat-adressen opnieuw te onderhandelen; de server is idempotent voor `CreateSession` met dezelfde UUID: er wordt alleen opnieuw ge-holed, niet opnieuw een sessie aangemaakt. Het totale budget voor één herstel is 60 seconden; na een mislukking wordt er met backoff van 2/3/5/8/10 seconden opnieuw geprobeerd.

Wanneer de sessie aan de serverzijde niet meer bestaat (bijv. de remote `--timeout` is verstreken of de daemon is herstart), zal de nieuwe bootstrap een nieuwe sessie aanmaken; de `conv_id` van het oude pad komt niet meer overeen, het herstel faalt; gebruik in dit geval `bbb --restart user@host` om op te ruimen en opnieuw te verbinden.

Diagnose-schakelaars (niet instellen tijdens normaal gebruik): `BBB_ROAM_TEST_SEC=<seconden>` forceert een herstel wanneer de sessie dat aantal seconden heeft bereikt; `BBB_ROAM_TEST_SSH_ONLY=1` slaat de eerste twee stappen over en gebruikt alleen de SSH-bootstrap.

### Daemon en beveiliging

- Het socket-directory wordt genormaliseerd; de eigenaar en `0700`-rechten worden geverifieerd, de socket zelf heeft `0600`-rechten.
- Voor het eerste pakket wordt een client met een ander UID geblokkeerd via `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- De daemon neemt alleen verouderde sockets over die exact overeenkomen met `--sock` op de commandoregel en het eigen pad, en waarvan de tegenpartij is afgesloten of niet reageert.
- Linux gebruikt `pidfd_open` + `pidfd_send_signal`, overige Unix-systemen verifiëren in de achtergrond de identiteit opnieuw, wat de TOCTOU door PID-hergebruik elimineert.
- PTY-invoer, exec stdin (Unix) en de daemon-outputwachtrij hebben allemaal een backpressure-limiet van 4 MiB, om blokkeren of overbeladen van de gehele machine te voorkomen.

## Details prestatie-evaluatie

${ ./bench/detail.md }
