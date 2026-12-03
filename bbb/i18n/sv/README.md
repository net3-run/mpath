# Plattformsoberoende multipatsterminal för dåliga nätverksförhållanden

`bbb` är ett plattformsoberoende verktyg för interaktiva terminalsessioner och körning av enkelradskommandon under dåliga nätverksförhållanden. Det använder [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) för att initiera SSH-kontrollplanet och automatiskt starta en fjärrsession. Via [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) görs samtidiga försök med UDP-håltagning över fyra kanaler – offentlig IPv4, offentlig IPv6, överläggsnätverk och LAN – samt aggregering över en delad TCP-anslutning, medan [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) tillhandahåller statussynkronisering, vidarebefordran av markörstil och lokal förutsägelse av tangenttryckningar.

Alla sessioner delar samma portpool i bakgrundsdaemonen. Efter växling mellan wifi och mobilnät eller tillfälliga nätverksavbrott görs automatiskt en ny håltagning och den ursprungliga sessionen återställs, utan att fjärrterminalen behöver avslutas eller `tmux` läsas in på nytt.

## Prestandajämförelse

${ ./bench/overview.md }

## Installation

Kör `bbb` på båda sidor. Efter bygge i det här repot kan distributionen konfigureras enligt `~/.config/action`, eller så kan du kompilera lokalt direkt:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Användning

Syntaxen för interaktiv inloggning och enkelradskommandon är densamma som i `ssh`; vid TTY och fjärrkommando allokeras en PTY automatiskt, eller så hoppas allokeringen över, enligt SSH-konventionerna.

```bash
# Interaktiv inloggning på fjärrterminal
bbb user@host

# Körning av ett enkelradskommando på fjärrvärden (ingen PTY allokeras)
bbb user@host ls -la

# Tvinga PTY-allokering för att starta ett interaktivt fjärrprogram
bbb -t user@host tmux attach

# Direktanslutning till en känd daemonport och sessions-UUID utan SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Starta om daemonen på fjärrvärden (kör efter uppgradering av fjärrvärdens bbb)
bbb --restart user@host

# Starta endast om den lokala daemonen
bbb --restart

# Visa lokala bbb-processer, anslutningar och håltagningsstatus
bbb --status

# Visa även fjärrvärdens status (hämtar en ögonblicksbild via SSH)
bbb --status user@host

# Maskinläsbar utdata
bbb --status --json
```

När klientens och fjärrvärdens `bbb` använder inkompatibla bootstrapprotokoll rapporteras versionsavvikelsen direkt under bootstrapfasen, utan tyst nedgradering. Efter uppgradering av binärerna på båda sidor använder du `bbb --restart user@host` för att få fjärrvärdens daemon att byta till den nya binären. Omstarten avslutar de sessioner som körs i den daemonen.

### Kommandoradsargument

- `-t`, `--tty`: Tvinga allokering av en pseudoterminal även om ett fjärrkommando har angetts.
- `-T`, `--no-tty`: Inaktivera allokering av pseudoterminal; kan inte kombineras med `-t`.
- `-p`, `--port <PORT>`: Åsidosätt fjärrvärdens SSH-port.
- `-i`, `--identity <PATH>`: Ange sökväg till den privata SSH-nyckeln.
- `--ssh-host-key <POLICY>`: Policy för SSH-värdnycklar; alternativen är `strict`, `accept-new` (standard) och `no`.
- `--remote-bin <BIN>`: Namn på den körbara `bbb`-fil som startas på fjärrvärden via SSH; standardvärdet är `bbb`.
- `--predict <MODE>`: Förutsägelse av lokal ekning; alternativen är `always` (standard), `adaptive`, `never` och `experimental`.
- `--ports <N>`: Antal UDP-portar som binds samtidigt per adressfamilj; intervallet är `1..=8` och standardvärdet `4`.
- `--tcp-only`: Inaktivera UDP-håltagning och använd den delade TCP-kanalen direkt.
- `--timeout <SEC>`: Antal sekunder utan heartbeats eller datapaket innan fjärrsessionens PTY återvinns; standardvärdet är `86400`, och `0` innebär att ingen återvinning sker.
- `--daemon-idle <SEC>`: Antal sekunder efter att antalet sessioner har nått noll innan daemonen avslutas och socketen tas bort; standardvärdet är `60`, och `0` innebär att daemonen körs permanent.
- `--sock <PATH>`: Åsidosätt sökvägen till Unix-socketen för den lokala användardaemonen.
- `--restart`: Starta om användardaemonen; med `[user@]host` startas den angivna värden om via SSH, annars startas den lokala daemonen om.
- `--direct <ADDR>`: Anslut direkt till UDP/TCP-slutpunkten för en körande daemon, utan SSH.
- `--uuid <HEX>`: En 32-siffrig hexadecimal sessionsnyckel som används tillsammans med `--direct`.
- `--status`: Skriv ut status för den lokala daemonen och dess sessioner; med `[user@]host` skrivs även fjärrstatus ut.
- `--json`: Skriv ut resultatet från `--status` eller `--ls` i JSON-format.
- `--daemon`: Starta uttryckligen i bakgrundsläge som en daemon med delade portar.
- `--serve-session`: Utför bootstrap med `MPCTL1`-ramar via standardinmatning och standardutmatning och överlåt den enskilda sessionen till användardaemonen.
- `--ls`: Lista aktiva sessioner i den lokala användardaemonen.
- `--attach <ID>`: Återanslut till PTY:n för en aktiv lokal session och synkronisera helskärmsbilden från ram 0. I en TTY kan `Ctrl-^ d` användas för att behålla fjärrsessionen och koppla från, och `Ctrl-^ .` för att bryta anslutningen.
- `--kill <ID>`: Avsluta en aktiv session med det angivna 32-siffriga hexadecimala sessions-ID:t.

### Statusvisning

`bbb --status` läser de versionerade ögonblicksbilder som varje process skriver till körningskatalogen, som standard `<socket 目录>/bbb-stat/<pid>.stat`. De uppdateras en gång i sekunden och rensas när processen avslutas eller efter 30 sekunder utan kontakt. Därför:

- Inga nya IPC-meddelanden utväxlas mellan `--status` och daemonen, vilket innebär att det inte finns någon koppling till protokollversioner;
- Status kan fortfarande läsas om daemonen hänger sig eller innan nätverket har återställts;
- Ögonblicksbilderna har en fast storleksgräns och sökvägstabellen innehåller högst 32 poster, så storleken växer inte linjärt med antalet sökvägar.

Utdata består av tre avsnitt: `daemon` visar lyssningsportar, antal sessioner och policy för avslut vid inaktivitet; `client` visar motpart, sessionens varaktighet, fas, RTT/paketförlust, totalt mottaget/skickat och antal sökvägar; `paths` visar per slot lane-typ, status, RTT, paketförlust, fönster, data under överföring, totalt mottaget/skickat samt lokal adress och motpartsadress. I terminalen färgkodas utdata efter status; utanför en terminal eller med `--json` matas ren text respektive JSON ut.

### Återställning vid dåliga nätverksförhållanden

Återställning är aktiverad som standard och kräver ingen konfiguration. Klienten betraktar anslutningen som förlorad efter 600 ms tystnad och återställer den i följande ordning:

1. Gör en ny håltagning med de senast kända kandidatadresserna (UDP, tidsbudget 2,5 sekunder);
2. Anslut samtidigt direkt till motpartens delade TCP-port; den som lyckas först vinner;
3. Om båda misslyckas görs en ny bootstrap via SSH: fjärrvärdens `--serve-session` startas, parternas senaste håltagningsprofiler utbyts, servern gör en ny håltagning mot klientens nya adress och den nya länken läggs dynamiskt till samma mpath-session utan avbrott (uuid är oförändrat och fjärr-PTY:n samt strömstatus bevaras).

Bedömningen av om kontakten är förlorad baseras på de paket som klienten tar emot. För att inaktiva sessioner inte ska feltolkas skickar daemonen vid inaktivitet en statussynkronisering (PTY) eller en heartbeat på 2 byte (exec) en gång i sekunden och svarar omedelbart på varje heartbeat från klienten. Återställning påbörjas först när båda riktningarna verkligen är tysta. Steg 3 använder SSH:s vanliga utgående TCP-anslutning för att omförhandla kandidatadresser. Serverns `CreateSession` är idempotent för samma uuid: endast en ny håltagning görs, och sessionen skapas inte om. Den totala tidsbudgeten för en återställning är 60 sekunder; vid misslyckande görs nya försök med backoff på 2/3/5/8/10 sekunder.

Om serversessionen inte längre finns (till exempel efter att fjärrvärdens `--timeout` har löpt ut eller daemonen har startats om) skapar en ny bootstrap en ny session. Den gamla länkens `conv_id` matchar inte längre och återställningen misslyckas. Rensa då med `bbb --restart user@host` och anslut igen.

Diagnostikinställningar (ska inte anges vid normal användning): `BBB_ROAM_TEST_SEC=<sekunder>` tvingar fram en återställning när sessionen har pågått i det angivna antalet sekunder; `BBB_ROAM_TEST_SSH_ONLY=1` hoppar över de två första stegen och gör endast en ny bootstrap via SSH.

### Daemon och säkerhet

- Efter att socketkatalogen har normaliserats verifieras dess ägare och behörigheten `0700`; själva socketen har behörigheten `0600`.
- Före det första paketet blockeras klienter med annat UID med `SO_PEERCRED` (Linux) respektive `getpeereid` (macOS).
- Daemonen tar endast över inaktuella socketar som exakt matchar både kommandoradens `--sock` och daemonens egen sökväg, och vars motpart har avslutats eller inte svarar.
- I Linux används `pidfd_open` + `pidfd_send_signal`; på övriga Unix-system verifieras identiteten igen i bakgrunden, vilket eliminerar TOCTOU-problem orsakade av återanvändning av PID:er.
- PTY-inmatning, stdin för exec (Unix) och daemonens utdataköer har alla en backpressure-gräns på 4 MiB för att undvika blockeringar eller att hela systemet överbelastas.

## Detaljer om prestandamätningarna

${ ./bench/detail.md }
