# Alustarippimaton monipolutuinen heikkoverkkopääte

`bbb` on alustarippimaton heikkoverkkopääte ja yksirivikomentojen suoritusohjelma. Se käyttää [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) SSH-kontrollitasohahmon käynnistykseen ja etäistunnon automaattiseen aloitukseen, [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) yrittää samanaikaisesti julkisen IPv4-/IPv6-yhteyden, päivitysverkon ja LAN:n neljää kanavaa UDP-porroauksiin sekä jaetun TCP:n aggregointiin, ja [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) tarjoaa tilan synkronoinnin, kursorin tyylin läpäistävyyden ja paikallisen näppäinten ennustamisen.

Kaikki istunnot jakavat saman taustadaemon-portin. Wi-Fi:n ja soluvälineen vaihtamisen tai tilapäisen verkkoväistyksen jälkeen porroavaukset suoritetaan uudelleen ja alkuperäinen istunto palautetaan automaattisesti, ilman etäpäätteen lopettamista tai `tmux`:n uudelleen lataamista.

## Suorituskyvyn vertailu

${ ./bench/overview.md }

## Asennus

Suorita `bbb` molemmissa päässä samanaikaisesti. Voit jakaa asennuksen tämän varaston rakentamisen jälkeen `~/.config/action`-asetusten mukaisesti tai kääntää suoraan paikallisesti:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Käyttö

Interaktiivisen kirjautumisen ja yksirivikomentojen syntaksi vastaavat `ssh`:ää; kun kohdataan TTY:n ja etäkomentojen, PTY allokoidaan tai ohitetaan automaattisesti SSH:n mukaisesti.

```bash
# Interaktiivinen kirjautuminen etäpäätteeseen
bbb user@host

# Etäyksirivikomennon suoritus (ei PTY-allokaatiota)
bbb user@host ls -la

# Pakotettu PTY-allokaatio etäisen interaktiivisen ohjelman käynnistämiseksi
bbb -t user@host tmux attach

# Suora yhteys tunnettuun daemon-porttiin ja istunnon UUID:aan ilman SSH:ää
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Etädaemonin uudelleenkäynnistys (suorita etäisen bbb:n päivittämisen jälkeen)
bbb --restart user@host

# Vain paikallisen daemonin uudelleenkäynnistys
bbb --restart

# Paikallisen bbb-prosessin, yhteyden ja porroauksen tilan katselu
bbb --status

# Etäisjärjestelmän tilan katselu samanaikaisesti (otetaan yksi välitiedotus SSH:n kautta)
bbb --status user@host

# Koneelle luettava tulostus
bbb --status --json
```

Kun asiakkaan ja etäisen `bbb`:n käynnistysprotokolla eivät vastaa toisiaan, versiotyhmä ilmoitetaan välittömästi käynnistysvaiheessa ilman hiljaista palautumista. Kun molemmat binaarit on päivitetty, käytä `bbb --restart user@host` -komentoa, jotta etäinen daemon siirtyy käyttämään uutta binaaria; uudelleenkäynnistys lopettaa kyseisen daemonin käynnissä olevat istunnot.

### Komentorivivalinnat

- `-t`, `--tty`: Pakottaa PTY-allokaation myös etäkomentoa määritettäessä.
- `-T`, `--no-tty`: Poikkeuttaa PTY-allokaation; ei voi käyttää yhdessä `-t`:n kanssa.
- `-p`, `--port <PORT>`: Korvaa etäisen SSH-portin.
- `-i`, `--identity <PATH>`: Määrittää SSH-salavälineen polun.
- `--ssh-host-key <POLICY>`: SSH-isäntäavainpolitiikka, vaihtoehdot `strict`, `accept-new` (oletus), `no`.
- `--remote-bin <BIN>`: Etäisen SSH:n käynnistämän `bbb`-suoritettavan ohjelman nimi, oletus `bbb`.
- `--predict <MODE>`: Paikallinen takaisinheijastuksen ennustaminen, vaihtoehdot `always` (oletus), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Jokaiselle osoiteperheelle samanaikaisesti liitettyjen UDP-porttien määrä, välillä `1..=8`, oletus `4`.
- `--tcp-only`: Poikkeuttaa UDP-porroauksen ja käyttää suoraan jaettua TCP-kanavaa.
- `--timeout <SEC>`: Sekunteina, kuinka kauan nollasyke- ja nollapakettiliittymän jälkeen etäistunnon PTY palautetaan; oletus `86400`, `0` ei palautusta.
- `--daemon-idle <SEC>`: Sekunteina, kuinka kauan istuntoluvun palattua nollaan daemon poistuu ja poistaa soketin; oletus `60`, `0` pysyvänä.
- `--sock <PATH>`: Korvaa paikallisen käyttötason daemonin Unix-soketin polun.
- `--restart`: Uudelleenkäynnistää käyttötason daemonin; kun `[user@]host` määritetään, uudelleenkäynnistys suoritetaan SSH:n kautta kyseiselle koneelle, muuten paikalliselle koneelle.
- `--direct <ADDR>`: Suora yhteys käynnissä olevan daemonin UDP/TCP-päätepisteeseen ilman SSH:ää.
- `--uuid <HEX>`: 32-bittinen heksadecimaalinen istunnon avain, joka käytetään yhdessä `--direct`:n kanssa.
- `--status`: Tulostaa paikallisen daemonin ja istunnon tilan; kun `[user@]host` määritetään, tulostetaan myös etäinen tila.
- `--json`: Tulostaa `--status`:n tai `--ls`:n tulokset JSON-muodossa.
- `--daemon`: Käynnistää eksplisiittisesti taustalla jaettujen porttien daemon-tilaan.
- `--serve-session`: Suorittaa `MPCTL1`-kehyksen käynnistyksen standardin syötteen ja tulosteen kautta ja luovuttaa yksittäisen istunnon käyttötason daemonin hoitoon.
- `--ls`: Luetteloo paikallisen käyttötason daemonin elävät istunnot.
- `--attach <ID>`: Kytkeytyy uudelleen paikallisen elävän istunnon PTY:yn ja synkronoi koko näytön kehyksestä 0; TTY:ssä voi käyttää `Ctrl-^ d` säilyttämään etäistunnon ja irrottautumaan sekä `Ctrl-^ .` irtailemiseen.
- `--kill <ID>`: Lopettaa määritetyn 32-bittisen heksadecimaalisen istunnon ID:n elävän istunnon.

### Tilan katselu

`bbb --status` lukee jokaisen prosessin kirjoittamat versionoidut välitiedotusotokset ajokansioista, oletuspolku `<socket 目录>/bbb-stat/<pid>.stat`, päivitetään joka sekunti ja siivotaan, kun prosessi on poistunut tai ollut irtaana 30 sekuntia. Siksi:

- `--status`:n ja daemonin välillä ei ole uusia IPC-viestejä, joten ei ole protokollaversioiden kytkyäkään;
- tilaa voi lukea myös daemonin jumitilanteen tai verkkoon pääsyn palautumisen jälkeen;
- välitiedotusotoksen koko on rajattu; polkujen taulukossa on enintään 32 kohdetta, eikä se kasva lineaarisesti polkujen määrän mukaan.

Tulostus on jaettu kolmeen osaan: `daemon` lukee kuunteluportit, istuntoluvun ja tyhjyyden lopettamisen politiikan; `client` lukee vastapään, istunnon keston, vaiheen, rtt/paketinmenetys, kumulatiivinen lähetys/otto ja polkujen määrän; `paths` lukee slotin mukaan kaislantyyppi, tila, rtt, paketinmenetys, ikkuna, lentävä, kumulatiivinen lähetys/otto sekä oma/vastapuolen osoite. Pääteessä väritetään tilan mukaan, epäpääteessä tai `--json`-tilassa tulostetaan puhtaana tekstiä tai JSON:aa.

### Heikkoverkon palautus

Palautus on oletuksena päällä eikä sitä tarvitse konfiguroida. Kun asiakas on hiljaa 600 ms, yhteys katetaan, ja palautus suoritetaan seuraavassa järjestyksessä:

1. Uudelleen porroaus viimeisimmällä tunnetulla vaihtoehdosoitteella (UDP, 2,5 sekunnin budjetti);
2. Samanaikainen suora yhteys vastapään jaettuun TCP-porttiin; ensimmäinen menestyvä voittaa;
3. Kun molemmat epäonnistuvat, käynnistys suoritetaan uudelleen SSH:n kautta: etäinen `--serve-session` käynnistetään, molemmat osapuolet vaihtavat uusimmat porroausprofiilit, palvelin suorittaa uudelleen porroauksen asiakkaan uudelle osoitteelle, ja uusi linkki liitetään saman mpath-istunnon yhteyteen (uuid ei muutu, etäisen PTY:n ja virran tila säilyy).

Yhteyden menon perusteena on asiakkaan vastaanottamat viestit. Välttääkseen tyhjien istuntojen virheellinen tulkinta, daemon lähettää tyhjyydessä pakotettuna tilan synkronoinnin (PTY) tai 2 tavun sykeviestin (exec) joka sekunti ja vastaa asiakkaan jokaiseen sykkeeseen välittömästi; vain todellinen kaksisuuntainen hiljaisuus laukaisee palautuksen. Vaihe 3 käyttää tavanomaista lähtevää TCP:ta (SSH) vaihtoehdosoitteiden uudelleenneuvotteluun; palvelimen `CreateSession` on idempotentti samalle uuid:lle, se sukee vain uudelleen porroauksen, ei uuden istunnon. Yhden palautusyrityksen kokonaisbudjetti on 60 sekuntia, epäonnistumisen jälkeen taivutetaan 2/3/5/8/10 sekunnin välein.

Kun palvelimen istuntoa ei enää ole olemassa (esim. etäisen `--timeout`:n määräaika on umpeen tai daemon on käynnistetty uudelleen), uudelleenkäynnistys luo uuden istunnon, ja vanhan linkin `conv_id` ei enää vastaa, joten palautus epäonnistuu; käytä tässä tapauksessa `bbb --restart user@host` siivoamaan ja yhdistämään uudelleen.

Diagnostiikan kytkimet (älä aseta normaalissa käytössä): `BBB_ROAM_TEST_SEC=<sek>` pakottaa yhden palautuksen, kun istunto on edennyt kyseiseen sekuntiin; `BBB_ROAM_TEST_SSH_ONLY=1` ohittaa kaksi ensimmäistä vaihetta ja käyttää vain SSH-uudelleenkäynnistystä.

### Daemon ja tietoturva

- Sokettikansion normalisoinnin jälkeen tarkistetaan omistaja ja `0700`-oikeudet; socketin omat oikeudet ovat `0600`.
- Ennen ensimmäistä pakettia eri UID:ta käyttävät asiakkaat estetään `SO_PEERCRED`:n (Linux) / `getpeereid`:n (macOS) avulla.
- Daemon ottaa haltuunsa vain ne vanhat soketit, joiden komentorivin `--sock`-polku vastaa täsmälleen daemonin omaa polkua ja joiden vastapää on joko poistunut tai vastaamaton.
- Linux:ssä käytetään `pidfd_open` + `pidfd_send_signal` -yhdistelmää, muilla Unix-alustoilla identiteettiä tarkistetaan uudelleen taustalla, mikä poistaa PID:n uudelleenkäytöstä aiheutuvan TOCTOU-haavoittuvuuden.
- PTY-syötöllä, exec:in stdinillä (Unix) ja daemonin tulostusjonolla on kaikilla 4 MiB taustapainoraja, jotta estetään tukkeutuminen tai kokonaismäsy.

## Suorituskyvyn arviointi yksityiskohtaisesti

${ ./bench/detail.md }
