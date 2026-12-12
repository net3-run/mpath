# Þverskiptakerfi margleiða veikanet terminal

`bbb` er þverskiptakerfi veikanet skilvirk terminal og einra línu skipa keyrslutól. Það notar [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) til að fullkomna SSH stjórnborðsstyrkingu og sjálfvirklega ræsa fjarlæg skil, með [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) samstundis reynir á opinnet IPv4 / IPv6, ofanáttunet og LAN fjórðu kanal UDP holstíflun og deilda TCP samþættingu, og [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) veitir stöðusamhverfu, sýnikursor stillingargegnumsendingu og staðbundna lyklasmáttarspá.

Öll skil deila sama bakgrunns vörðunarferil gáttapól. Eftir Wi-Fi og flókningsnet skipti eða tímabundna netflakk endurræsa holstíflun sjálfvirklega og endurheimta upprunalega skil, án þess að fara úr fjarlæg terminal eða endurlaða `tmux`.

## Frammistöðusamanburður

${ ./bench/overview.md }

## Uppsetning

Keyra `bbb` á báðum öndum samstundis. Má bygga úr þessu vefriti og skilgreina dreifingu eftir `~/.config/action`, eða keyra staðbundna samþættingu beint:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Notkun

Skiptum skilvirk innskráning og einra línu skipa sagnfræði samsvarar `ssh`; þegar TTY og fjarlægir skipur kemur upp, er PTY sjálfvirklega úthlutað eða sleppt samkvæmt SSH venjum.

```bash
# Skilvirk innskráning í fjarlæg terminal
bbb user@host

# Fjarlæg einra línu skipa keyrsla ( án PTY úthlutunar )
bbb user@host ls -la

# Þvinga PTY úthlutun og komast inn í fjarlæg skilvirk forrit
bbb -t user@host tmux attach

# Beint tengist þekkt vörðunarferil gátt og skil UUID án SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Endurræsa fjarlæg vörðunarferil ( keyrt eftir fjarlæg bbb uppfæringu )
bbb --restart user@host

# Endurræsa aðeins staðbundinn vörðunarferil
bbb --restart

# Staðbundinn bbb ferill, tengingar og holstíflun stöðu
bbb --status

# Staðbundinn og fjarlæg veitustaða ( með einu SSH skugga )
bbb --status user@host

# Vél lesanleg úttaka
bbb --status --json
```

Þegar vinnslubúnaður og fjarlæg `bbb` styrkingarsamningur er mismunandi, er útgáfumismunur beint tilkynntur í styrkingsfasi, án þess að lækka sjálfvirklega. Eftir að endurnýja bæði hliðarnar, notast við `bbb --restart user@host` til að fjarlæg vörðunarferil skipti um nýjan tvo; endurræsing lokið við skil sem keyra á vörðunarferilnum.

### Skipalínum stiklar

- `-t`, `--tty`: Þvinga lögnuð terminal úthlutun jafnvel þegar fjarlæg skipa er tilgreind.
- `-T`, `--no-tty`: Gera lögnuð terminal úthlutu niðurlagt, má ekki blanda við `-t`.
- `-p`, `--port <PORT>`: Yfirskrefa fjarlæg SSH gátt.
- `-i`, `--identity <PATH>`: Tilgreina SSH einkalykil slóð.
- `--ssh-host-key <POLICY>`: SSH veitulykil stefna, valkostir `strict`, `accept-new` ( sjálfgefið ), `no`.
- `--remote-bin <BIN>`: Fjarlæg `bbb` keyrslufærileg skrá sem er kölluð með SSH, sjálfgefið `bbb`.
- `--predict <MODE>`: Staðbundin endursendingar spá, valkostir `always` ( sjálfgefið ), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Fjöldi UDP gátta sem eru samstundis tengd í hverri netstofnslu, bil `1..=8`, sjálfgefið `4`.
- `--tcp-only`: Gera UDP holstíflun niðurlagt, nota beint deilda TCP kanal.
- `--timeout <SEC>`: Sekúndur eftir núll hjartslag og núll pakka tengsl áður en fjarlæg skil PTY er tekin til baka, sjálfgefið `86400`, `0` þýtir engin til baka taka.
- `--daemon-idle <SEC>`: Sekúndur áður en vörðunarferil hleypur og fjarlægr stakker eftir að skilfjöldi náði núlli, sjálfgefið `60`, `0` þýtir alltaf keyrum.
- `--sock <PATH>`: Yfirskrefa staðbundinn notenda stigs vörðunarferil Unix stakker slóð.
- `--restart`: Endurræsa notenda stigs vörðunarferil; með `[user@]host` endurræst veitan með SSH, án þess er staðbundinn endurræstur.
- `--direct <ADDR>`: Beint tengist keyrandi vörðunarferil UDP/TCP enda án SSH.
- `--uuid <HEX>`: 32 stafa hexadecimal skil lykill notaður með `--direct`.
- `--status`: Sýna staðbundinn vörðunarferil og skil stöðu; með `[user@]host` sýna einnig fjarlæg stöðu.
- `--json`: Útgefa `--status` eða `--ls` niðurstöður sem JSON.
- `--daemon`: Ræsa skýrlega í bakgrunns deild gátt vörðunarferil ham.
- `--serve-session`: Keyra `MPCTL1` ramma styrkingu með staðlaðri inntök og útgif, gefa eina skil í hönd notenda stigs vörðunarferil.
- `--ls`: Listar lifandi skil í staðbundnum notenda stigs vörðunarferil.
- `--attach <ID>`: Endurkjá sig við staðbundinn lifandi skil PTY og samtíma mynda frá ramma 0 í fullri skjá; í TTY má nota `Ctrl-^ d` til að geyma fjarlæg skil og skilja, `Ctrl-^ .` til að skera.
- `--kill <ID>`: Ljúka við tilgreindan 32 stafa hexadecimal skil ID lifandi skil.

### Stöðugreining

`bbb --status` les útgáfu merktar skugga sem hver ferill skráir í keyrslumöppu, sjálfgefið `<socket 目录>/bbb-stat/<pid>.stat`, frásýn á sekúndu, hreinsað eftir að ferill slekkur eða er aðskilin 30 sekúndur. Þess vegna:

- Engin ný IPC boð milli `--status` og vörðunarferil, þannig engin samningsútgáfu samloðun;
- Stöðu má lesa sjálfvirklega áður en vörðunarferil deyur eða net endurheimt;
- Skugga stærð hefur föst hámark, slóðatöluborð mætir 32 færslur, eyðkennist ekki línulega með slóðafjölda.

Útgaft er skipt í þrír hlutar: `daemon` listar hlustandi gáttir, skil fjölda og hvílu útskrá stefna; `client` listar mótspila, skil tíma, fasar, rtt/pakka tap, allra móttaka og út sendinga og slóðafjölda; `paths` listar samkvæmt slot lane tegund, stöðu, rtt, pakka tap, glugga, á vegi, allra móttaka og út sendinga og aðra/hliðar netefni. Í terminal litast eftir stöðu, utan terminal eða með `--json` útgefinn hreint texta eða JSON.

### Veikanet endurhæfing

Endurhæfing er sjálfgefið virk, engin stilling nauðsynleg. Vinnslubúnaður ákvarðar aðskilnað eftir 600 ms hagnýta, endurhæfing fer fram í eftirfarandi röð:

1. Endurræsa holstíflun með síðasta þekktum valkostur netefni (UDP, 2.5 sekúndur fjárhagsstefna);
2. Samstundis beint tengist mótpola deilda TCP gátt, sá sem þarf ákvarðar fyrstur vinnur;
3. Þegar báðir tapa, endurræsa SSH styrkingu: ræsa fjarlæg `--serve-session`, skipta um nýjasta holstíflun skrá fyrir báða, miðill holstíflir aftur í nýjan vinnslubúnað netefni, og nýr tengsl er hita bætt við sama mpath skil (uuid breytt ekki, fjarlæg PTY og streymi stöð heldur).

Aðskilnaðar staðla er boð sem vinnslubúnaður tekur móttekna. Til að forðast hvílu skil vera ranglega greindur, sendir vörðunarferil hvílu tíma hverja sekúndu stöðu samtíma (PTY) eða 2 bytes hjartslag (exec), og svara samstundis hverju vinnslubúnað hjartslagi; aðeins þegar tvíhylta hagnýta kemur á farið endurhæfing. Skref 3 notar venjulega út gangi TCP SSH til að endurnýta valkostur netefni, miðill er óvirkur fyrir sama uuid `CreateSession`, aðeins endurræs holstíflun, ekki endurgera skil. Ein endurhæfing hefur 60 sekúndur fjárhagsstefna, eftir misskapi endurræsa með 2/3/5/8/10 sekúndur afturhrun.

Þegar miðull skil er ekki lengur til ( t.d. fjarlæg `--timeout` lauk eða vörðunarferil endurræstur ), endurræs styrking mynda nýr skil, gömul tengsl `conv_id` passar ekki lengur, endurhæfing mistekst; þá notast við `bbb --restart user@host` til að hreinsa og endurtengja.

Greiningarrostar (ekki ætti að stilla í venjulegri notkun): `BBB_ROAM_TEST_SEC=<sek>` þvingar endurræsingu einu skipti þegar samtal er komið að þessari sekúndutölu; `BBB_ROAM_TEST_SSH_ONLY=1` sleppur fyrri tveimur skrefunum og framkvæmir eingörum SSH-endurræsingu。

### Vörðunarferlar og öryggi

- Eftir normalíseringu stakkamöppu er eigandi og `0700` réttindi staðfest; stakkur sjálfur er `0600`.
- Áður en fyrsti pakkinn kemur, er mismunandi UID vinnslubúnaður hindraður með `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Vörðunarferill tekur aðeins við gömlum stökum sem passa nákvæmlega við `--sock` í skipalínunni og eigin slóð og þar sem mótspili er lokið eða svara ekki.
- Linux notar `pidfd_open` + `pidfd_send_signal`; aðrir Unix kerfi staðfesta auðkennið aftur í bakgrunni til að fjarlægja TOCTOU sem stafar af endurnotkun PID.
- PTY inntak, exec stdin (Unix) og út sendingar köðskuborð vörðunarferils eru öll háð 4 MiB bakþrýstings marki til að forðast stöðvað eða niðurdrag á öllu kerfi.

## Frammistöðumælingar í smáatriðum

${ ./bench/detail.md }
