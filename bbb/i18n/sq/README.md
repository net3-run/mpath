# Terminal ndërplatformë me shumë rrugë për rrjete të dobëta

`bbb` është një terminal ndërplatformë për rrjete të dobëta, ndërveprues, si dhe mjet për ekzekutim komandash me një rresht. Përdor [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) për bootstrap të planit të kontrollit SSH dhe ngritjen automatike të sesioneve në distancë; përmes [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) përprovon njëkohësisht hapjen e vrimave UDP në katër kanale — IPv4/IPv6 publikë, rrjet mbulesë dhe LAN — si dhe agregimin TCP të përbashkët, ndërsa [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) siguron sinkronizimin e gjendjes, kalimin e stilit të kursorit dhe parashikimin e shtypjeve lokale.

Të gjitha sesionet ndajnë të njëjtin rezervë portesh të procesit mbikëqyrës në sfond. Pas kalimit midis Wi-Fi dhe rrjetit celullor ose një prishjeje të përkohshme të rrjetit, hapja e vrimave rifletohet automatikisht dhe sioni rimëkthehet, pa nevojë për dalje nga terminali në distancë ose ripërkallim i `tmux`.

## Krahasimi i performancës

${ ./bench/overview.md }

## Instalimi

Ekshekuto `bbb` njëkohësisht në të dyja anët. Pas ndërtimit në këtë repozitor, mund t'i shpërndani sipas konfigurimit `~/.config/action`, ose të kompiloni direkt lokalisht:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Përdorimi

Sintaksa për hyrjen ndërvepruese dhe komandat me një rresht është njësoj si te `ssh`; kur haset TTY dhe komandë në distancë, PTY caktohet ose anashkalohet automatikisht sipas konventave të SSH.

```bash
# Hyrje ndërvepruese në terminalin e largët
bbb user@host

# Ekzekutim komande me një rresht në distancë (pa caktim PTY)
bbb user@host ls -la

# Detyrim i PTY për hyrje në program ndërveprues në distancë
bbb -t user@host tmux attach

# Lidhje direkte me portin mbikëqyrës të njohur dhe UUID sesioni, pa SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Rivendosje e procesit mbikëqyrës në distancë (ekzekutohet pas përditësimit të bbb në distancë)
bbb --restart user@host

# Vetëm rivendosje e procesit mbikëqyrës lokal
bbb --restart

# Shikimi i procesit bbb lokal, lidhjeve dhe gjendjes së hapjes së vrimave
bbb --status

# Shikimi gjithashtu i gjendjes së hostit në distancë (dhënie e një skedari me SSH)
bbb --status user@host

# Dalje e lexueshme nga kompjuteri
bbb --status --json
```

Kur protokoli i ngritjes midis klientit dhe `bbb` në distancë nuk përputhet, gjatë fazës së ngritjes raportohet direkt mosputhja e versionit, pa degradim i heshtur. Pas përditësimit të dy binarëve, përdorni `bbb --restart user@host` që procesi mbikëqyrës në distancë të përdorë binarin e ri; rivendosja do të përfundojë sesionet në shkim në atë proces mbikëqyrës.

### Argumentet e vijës së komandës

- `-t`, `--tty`: Cakton terminalin e fals edhe kur është specifikuar komandë në distancë.
- `-T`, `--no-tty`: Çaktivizon caktimin e terminalit të fals; nuk mund të përdoret bashkë me `-t`.
- `-p`, `--port <PORT>`: Mbulton portin SSH në distancë.
- `-i`, `--identity <PATH>`: Specifikon shtegun e çelimit privat SSH.
- `--ssh-host-key <POLICY>`: Strategjia e çelësit host SSH; opsionet: `strict`, `accept-new` (parazgjedhur), `no`.
- `--remote-bin <BIN>`: Emri i skedaryt ekzekutues `bbb` që niset në distancë përmes SSH; parazgjedhur: `bbb`.
- `--predict <MODE>`: Parashikim i eko-lokal; opsionet: `always` (parazgjedhur), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Numri i porteve UDP të lidhura njëkohësisht për çdo familje adreshesh; diapazoni `1..=8`, parazgjedhur: `4`.
- `--tcp-only`: Çaktivizon hapjen e vrimave UDP dhe përdor direkt kanalin TCP të përbashkët.
- `--timeout <SEC>`: Sekondat për t'u rikthyer PTY e sesionit në distancë pas zero batesh dhe zero pakotes; parazgjedhur: `86400`, `0` nënkupton pa rikthim.
- `--daemon-idle <SEC>`: Sekondat derisa procesi mbikëqyrës të dalë dhe të heqë socket pas rikthimit në zero të sesioneve; parazgjedhur: `60`, `0` nënkupton vazhdeshëm aktiv.
- `--sock <PATH>`: Mbulton shtegun Unix të socket-it të procesit mbikëqyrës në nivel përdoruesi lokal.
- `--restart`: Rivendos procesin mbikëqyrës në nivel përdoruesi; me `[user@]host` rivendos atë host përmes SSH, pa të rivendos lokalisht.
- `--direct <ADDR>`: Lidhje direkte me përfundimin UDP/TCP të procesit mbikëqyrës në shkim, pa SSH.
- `--uuid <HEX>`: Çelësi i sesionit 32-bites në sistemin shtatëmbëdhjetash që përdoret bashkë me `--direct`.
- `--status`: Del gjendjen e procesit mbikëqyrës dhe sesioneve lokale; me `[user@]host` del gjithashtu gjendjen në distancë.
- `--json`: Del rezultatin e `--status` ose `--ls` në format JSON.
- `--daemon`: Nisja qartësisht në mënyrë procesi mbikëqyrës me porte të përbashkëta në sfond.
- `--serve-session`: Kryen ngritjen e kornizave `MPCTL1` përmes hyrjes/daljes standarde dhe e beson sesionin e vetëm procesit mbikëqyrës në nivel përdoruesi.
- `--ls`: Liston sesionet aktive te procesi mbikëqyrës lokal në nivel përdoruesi.
- `--attach <ID>`: Ri-lidhet me PTY të sesionit aktiv lokal dhe sinkronizon ekranin e plotë nga korniza 0; në TTY mund të përdorni `Ctrl-^ d` për të ruajtur sesionin në distancë dhe të shkoni pa mbyllur, `Ctrl-^ .` për të ndërprerë.
- `--kill <ID>`: Mbyll sesionin aktiv me ID 32-bites në sistemin shtatëmbëdhjetash të specifikuar.

### Shikimi i gjendjes

`bbb --status` lexon skedarët e versionuar që çdo proces shkruan në katalogun e ekzekutimit, parazgjedhur `<socket 目录>/bbb-stat/<pid>.stat`, rifreshon çdo sekondë dhe i pastron 30 sekonda pas daljes së procesit ose humbjes së kontaktit. Prandaj:

- `--status` nuk shton mesazhe IPC të rinj me procesin mbikëqyrës, prandaj nuk ka lidhje me versionin e protokolit;
- gjendja mund të lexohet edhe kur procesi mbikëqyrës është i paralizuar ose derisa rrjeti të rimëkthehet;
- madhësia e skedarit ka një kufi të fiksuar, tabela e rrugëve ka deri në 32 hyrje dhe nuk zmadhon në mënyrë lineare sipas numrit të rrugëve.

Dalja ndahet në tre segmente: `daemon` liston portet në dëgjim, numrin e sesioneve dhe strategjinë e daljes në pranim; `client` liston anën tjetër, kohëzgjatjen e sesionit, fazën, rtt/humbje paketash, transmetime dhe marrje totale dhe numrin e rrugëve; `paths` sipas slot-it liston llojin e lane, gjendjen, rtt, humbje paketash, dritaren, të dhënat në rrugë, transmetime dhe marrje totale si dhe adresat e anëve lokale/tjetër. Në terminal ngjyrosen sipas gjendjes, në jo-terminal ose me `--json` del tekst i thjeshtë ose JSON.

### Rimëkthim në rrjet të dobët

Rimëkthimi është aktivizuar parazgjedhurisht, pa nevojë për konfigurim. Kur klienti hesht për 600 ms, konsiderohet humbje kontakti dhe rimëkthimi kryhet në këtë rend:

1. Hapje e vrimave me adresat e fundit të njohura kandidate (UDP, buxhet 2.5 sekonda);
2. Njëkohësisht lidhje direkte me portin TCP të përbashkët të anës tjetër; i pari që arrin fiton;
3. Nëse të gjitha dështojnë, rifton ngritjen përmes SSH: nisen `--serve-session` në distancë, shkëmbehen ardhjet e fundme të hapjes së vrimave të dy anëve, ana serveri hap sërish vrima drejt adresave të reja të klientit dhe lidhja e re futet me ngrohtësi në të njëjtin sesion mpath (uuid nuk ndryshon, PTY dhe gjendja e rrjedhjes në distancë ruhen).

Kriteri i humbjes së kontaktit bazohet te mesazhet e marrë nga klienti. Për të shmangur që sesionet në pranim të konsiderohen gabimisht të humbura, procesi mbikëqyrës detyrimisht çdo sekondë dërgon sinkronizim gjendjeje (PTY) ose zemër 2-bajtesh (exec) dhe përgjigjet menjëherë çdo zemëri klienti; vetëm kur të dyja anët heshtin vërtet hyhet në rimëkthim. Hapi 3 varur nga rruga e thjeshtë e daljes TCP përmes SSH për rinegociim të adresave kandidate; ana serveri është idempotent për `CreateSession` me të njëjtin uuid, vetëm rifton vrimat, jo ndërtim sesioni të ri. Buxheti i përgjithshëm i një rimëkthimi është 60 sekonda; pas dështimit riprovohet me backoff 2/3/5/8/10 sekonda.

Kur sesioni i anës serverë nuk ekziston më (p.sh. kur `--timeout` në distancë ka skaduar ose procesi mbikëqyrës është rivendosur), rifrja e ngritjes krijon sesion të ri; `conv_id` i rrugës së vjetër nuk përputhet më dhe rimëkthimi dështon; në këtë rast, përdorni `bbb --restart user@host` për pastrim dhe ripërlidhje.

Çelësit e diagnostikimit (mos i vendosni në përdorim normal): `BBB_ROAM_TEST_SEC=<sekondë>` detyron rimëkthim kur sesioni arrin atë sekondë; `BBB_ROAM_TEST_SSH_ONLY=1` anashkalon dy hapat e parë dhe ec vetëm përmes SSH për rifrjën e ngritjes.

### Procesi mbikëqyrës dhe siguria

- Pas normalizimit të katalogut të socket-ve, verifikohen pronësia dhe permissions `0700`; socket vetë ka permissions `0600`.
- Para paketës së parë, bllokojmë klientët me UID të ndryshëm përmes `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Procesi mbikëqyrës merr vetëm socket-e të vjetra që korrespondojnë saktësisht me shtegun e `--sock` nga vija e komandës dhe ku ana tjetër ka dalë ose nuk përgjigjet.
- Në Linux përdoret `pidfd_open` + `pidfd_send_signal`; në Unix të tjërë, verifikimi i identitetit bëhet në sfond, duke eliminuar TOCTOU nga rikryqerja e PID.
- Hyrrja PTY, hyrrja exec stdin (Unix) dhe radha e daljes së procesit mbikëqyrës kanë të gjitha kufi backpressure 4 MiB, për të shmangur bllokimin ose mbushjen e sistemit.

## Detajet e vlerësimit të performancës

${ ./bench/detail.md }
