# Krossplattformterminal med fleirtju for svake nettforhold

`bbb` er ein krossplattform-interaktiv terminal og eit kjøretilsyn for eittlinjekommandoar i svake nettforhold. Han brukar [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) til å fullende SSH-kontrollplanopptenninga og automatisk starte fjerntsesjonar, medan [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) samstundes prøvar UDP-hullboring over fire kanalar for offentleg IPv4/IPv6, overdekkingnett og LAN, samt delte TCP-aggregering; [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) leverer statusynkronisering, gjennomgjeving av peikarstil og lokal tastforutsinging.

Alle sesjonar deler den same portpuljen i bakgrunns-daemonen. Viss Wi-Fi og mobilnettet byttest eller nettverket går midlært bort, blir det automatisk gjennomført ny hullboring og den opphavlege sesjonen gjenopprettast, utan at ein treng å avslutte fjerntterminalen eller laste på nytt `tmux`.

## Prestasjons samanlikning

${ ./bench/overview.md }

## Installasjon

Kjør `bbb` samstundes på begge endar. Etter bygging i dette lageret kan ein distribuere i henhold til `~/.config/action`, eller berre kompilerere lokalt:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Bruk

Syntaxen for interaktiv inlogging og eittlinjekommandoar er den same som for `ssh`; ved TTY og fjerntkommandoar blir PTY automatisk tildelt eller hoppa over i samsvar med SSH-konvensjonar.

```bash
# Interaktiv inlogging i fjerntterminal
bbb user@host

# Kjøring av fjernt eittlinjekommando (utan PTY-tilvising)
bbb user@host ls -la

# Tvinga PTY-tilvising for å gå inn i fjernt interaktivt program
bbb -t user@host tmux attach

# Direkte tilkobling til kjende daemon-port og sesjons-UUID utan SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Starte på nytt fjerndammen (kjør etter oppgradering av fjernt bbb)
bbb --restart user@host

# Berre starte på nytt lokal daemon
bbb --restart

# Vis lokal bbb-prosess, tilkoblingar og hullboringstatus
bbb --status

# Samstundes vise fjernt vertstatus (trekkjer eit snikblikk via SSH)
bbb --status user@host

# Maskinlesbar utskrift
bbb --status --json
```

Viss klientens og fjernt `bbb` si opptenningprotokoll er ulik, blir versjonssamanfall rapportert direkte i opptenningfasen, utan stillsett nedgradering. Etter at ein har oppgradert binærane på begge endar, bruk `bbb --restart user@host` for å la fjerndammen bytte til den nye binærfila; omstart vil avslutte sesjonar som kjører på denne daemonen.

### Kommandolinje-argument

- `-t`, `--tty`: Tvinga tilvising av pseudoterminal sjølv om ein fjerntkommando er spesifisert.
- `-T`, `--no-tty`: Deaktiverer pseudoterminaltilvising, kan ikkje brukast saman med `-t`.
- `-p`, `--port <PORT>`: Set over fjernt SSH-port.
- `-i`, `--identity <PATH>`: Spesifiser pasta til SSH privatnøkkel.
- `--ssh-host-key <POLICY>`: SSH-vertsnøkkelstrategi, moglegheiter: `strict`, `accept-new` (standard), `no`.
- `--remote-bin <BIN>`: Filnamn på den kørbare `bbb`-filen som startast fjernt via SSH, standard `bbb`.
- `--predict <MODE>`: Lokal ekkosforutsinging, moglegheiter: `always` (standard), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Tal UDP-portar bunde samstundes per adressefamilie, område `1..=8`, standard `4`.
- `--tcp-only`: Deaktiverer UDP-hullboring og brukar direkte delte TCP-kanal.
- `--timeout <SEC>`: Sekuttal før fjernt sesjons PTY blir innhenta etter null hjarteslag og null pakketilsagn, standard `86400`, `0` betyr ingen innhenting.
- `--daemon-idle <SEC>`: Sekuttal før daemonen avsluttast og sokklar fjernast etter at sesjonstalet har blitt null, standard `60`, `0` betyr permanent køyring.
- `--sock <PATH>`: Set over Unix-sokkelpasta for lokal brukarnivå-daemon.
- `--restart`: Starte på nytt brukarnivå-daemonen; med `[user@]host` startast han på nytt via SSH på verten, utan verten startast lokal.
- `--direct <ADDR>`: Koblast direkte til den kørende daemonen sin UDP/TCP-sluttpunkt utan SSH.
- `--uuid <HEX>`: 32-biters heksadesimal sesjonsnøkkel som brukast saman med `--direct`.
- `--status`: Utgå lokal daemon- og sesjonsstatus; med `[user@]host` utgang òg fjernt status.
- `--json`: Utgå resultatet frå `--status` eller `--ls` i JSON-format.
- `--daemon`: Starte eksplisitt i bakgrunnsdelenport-daemonmodus.
- `--serve-session`: Kjøre `MPCTL1`-rammeopptenning via standard inngang/utgang og overlate éin enkel sesjon til brukarnivå-daemonen.
- `--ls`: List levande sesjonar i lokal brukarnivå-daemonen.
- `--attach <ID>`: Tilslutte att til PTY-en for lokal levande sesjon og synkronisere heile skjermbilet frå ramme 0; i TTY kan ein bruke `Ctrl-^ d` for å halde fjernt sesjon og løyse seg, `Ctrl-^ .` for å kople av.
- `--kill <ID>`: Avslutte den spesifiserte levande sesjonen med 32-biters heksadesimal sesjons-ID.

### Statusvising

`bbb --status` les versjonerte snikblikk som kvar prosess skriv til kørekataloga, standard `<socket 目录>/bbb-stat/<pid>.stat`, forny kvar sekund, rydda etter at prosessen har avslutta seg eller vore borte i 30 sekund. Difor:

- det er ingen nye IPC-meldingar mellom `--status` og daemonen, og det finst dermed ingen protokollversjonssamanbinding;
- status kan lesast sjølv før daemonen har kome seg opp att etter eit opphald eller nettverket er gjenoppreetta;
- snikblikkstørrelse har fast øvste grense, pastetalet har maks 32 poster og aukar ikkje lineært med talet på pastar.

Utgangen er delt i tre delar: `daemon` listar lytteportar, sesjonstal og inaktivavsluttingsstrategi; `client` listar motpart, sesjonsvarigheit, fase, rtt/pakketap, samla inngang/utgang og tal på pastar; `paths` listar etter slot type lane, status, rtt, pakketap, vinda, i gang, samla inngang/utgang og lokal/motpartadresse. I terminal fargest det etter status, utan terminal eller med `--json` utgang rein tekst eller JSON.

### Gjenoppretting ved svake nettforhold

Gjenoppretting er standard på, utan behov for oppsetjing. Når klienten er stille i 600 ms blir kontakttap vurdert, og gjenoppretting skjer i følgjande rekkjefølgje:

1. ny hullboring med siste kjende kandidatadresse (UDP, 2,5 sekund budsjett);
2. samstundes direkte tilkobling til motparten sin delte TCP-port, den som lykkest først vinn;
3. ved heilt mislukk ny opptenning via SSH: starte fjernt `--serve-session`, utveksle nyaste hullboringprofil mellom partane, serveren bore hull mot klienten sin nye adresse, og den nye lanken blir varmt tilkopla same mpath-sesjon (uuid uendra, fjernt PTY og straumstatus bevart).

Avgjerda om kontakttap byggjer på meldinga klienten mottar. For å unngå at inaktive sesjonar blir feilaktig identifiserte, send daemenen tvungen statusynkronisering (PTY) eller 2-bytes hjarteslag (exec) kvar sekund når han er i ro, og svarer umiddelbart på kvart hjarteslag frå klienten; berre ved verkeleg toveges stilleheit startar gjenoppretting. Steg 3 relyr på vanleg utgåande TCP via SSH for forhandling om ny kandidatadresse; serveren sin `CreateSession` for same uuid er idempotent – berre ny hullboring, ingen ny oppbygging av sesjon. Totalt budsjett per gjenoppretting er 60 sekund, ved mislukk ligg ein i pause med 2/3/5/8/10 sekund før ny forsøk.

Når serversesjonen allereie ikkje lenger finst (t.d. fjernt `--timeout` er utgått eller daemonen er starta på nytt), vil ny opptenning opprette ein ny sesjon, `conv_id` frå den gamle lanken stemmer ikkje lenger overeins, gjenoppretting misslukkar; då bruker ein `bbb --restart user@host` for å rydde opp og tilkopple att.

Diagnostikkknappar (ikkje sett ved normal bruk): `BBB_ROAM_TEST_SEC=<sek>` tvingar ein gjenopretting når sesjonen har kjempa til det sekundalet; `BBB_ROAM_TEST_SSH_ONLY=1` hoppa over dei to fyrste stega og berre brukar SSH-nyopptenning.

### Daemon og tryggleik

- Sokkeldirektivet blir normalisert, og eigar og `0700`-rettar blir verifisert; sokkelen sjølv er `0600`.
- Før fyrste pakke blir klientar med annan UID stoppa via `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Daemonen overtek berre gamale sokklar som svarer til kommandolinja `--sock` og daemonen sin eigen pasta nøyaktig, og der motparten har avslutta eller ikkje svarer.
- Linux brukar `pidfd_open` + `pidfd_send_signal`, andre Unix-system verifiserer identitet i bakgrunnen, og eliminerer TOCTOU ved PID-vidbruk.
- PTY-inngang, exec stdin (Unix) og daemonen sin utgangskø køyrer alle med 4 MiB bakpressgrendse, for å unngå blokkering eller overlaste heile maskinen.

## Detaljert prestasjonstest

${ ./bench/detail.md }
