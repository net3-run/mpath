# Kross-platformos, több útvonalú gyenge hálózati terminál

A `bbb` egy kross-platformos gyenge hálózati interaktív terminál és egy soros parancsfuttató eszköz. A [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) használatával végzi az SSH vezérlési sík betöltését és automatikusan felindítja a távoli sessiont, a [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) segítségével pedig egyszerre próbálja a nyilvános IPv4 / IPv6, fedett hálózat és LAN négy csatornás UDP lyukasztást és a megosztott TCP aggregációt, míg a [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) biztosítja az állapot szinkronizálását, a kurzor stílus áthaladását és a helyi billentyűzet predikciót.

Minden session megosztja ugyanazt a háttér démon portpoolját. Wi-Fi és mobilhálózati váltás vagy átmeneti hálózati szünet után automatikusan újralyukaszt és visszaállítja az eredeti sessiont, anélkül, hogy ki kellene lépni a távoli terminálból vagy újratölteni a `tmux`-ot.

## Teljesítmény-összehasonlítás

${ ./bench/overview.md }

## Telepítés

Mindkét oldalon futtassa a `bbb`-t. A repository buildelése után a `~/.config/action` beállítás szerinti elosztás is lehetséges, vagy közvetlenül lokálisan fordulhat:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Használat

Az interaktív bejelentkezés és az egy soros parancsok szintaxisa megegyezik az `ssh`-ével; TTY és távoli parancs esetén az SSH-szerződés szerint automatikusan kioszt vagy kihagy a PTY-t.

```bash
# Interaktív bejelentkezés távoli terminálba
bbb user@host

# Távoli egy soros parancsfuttatás (PTY nélkül)
bbb user@host ls -la

# PTY kényszeres kiosztása távoli interaktív programhoz
bbb -t user@host tmux attach

# Közvetlen csatlakozás ismert démon porthoz és session UUID-hoz SSH nélkül
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Távoli démon újraindítása (távoli bbb frissítése után futtassa)
bbb --restart user@host

# Csak a helyi démon újraindítása
bbb --restart

# Helyi bbb folyamat, kapcsolat és lyukasztási állapot megtekintése
bbb --status

# Távoli主机 állapotának egyidejű megtekintése (SSH-n keresztül egyetlen snap-shot letöltése)
bbb --status user@host

# Gépi olvasható kimenet
bbb --status --json
```

Ha a kliens és a távoli `bbb` bootstrapping protokollja nem egyezik meg, a bootstrapping szakaszban közvetlenül verzió-egybeférhetetlenséget jelez, nem csendben esik le alacsonyabb szintre. Mindkét végpont binárisainak frissítése után a `bbb --restart user@host` paranccsal cserélje át a távoli démon új binárisára; az újraindítás megszakítja az adott démonon futó sessionokat.

### Parancssori argumentumok

- `-t`, `--tty`: Kényszerű pszeudo-terminal kiosztás, még távoli parancs megadása esetén is.
- `-T`, `--no-tty`: Pszeudo-terminal kiosztás letiltása, nem használható `-t`-vel egyidejűleg.
- `-p`, `--port <PORT>`: Távoli SSH port felülírása.
- `-i`, `--identity <PATH>`: SSH privát kulcs útvonala.
- `--ssh-host-key <POLICY>`: SSH gazdagepeckulcs-stratégia, elérhető opciók: `strict`, `accept-new` (alapértelmezett), `no`.
- `--remote-bin <BIN>`: A távoli oldalon SSH-n keresztül elindított `bbb` futtatható fájl neve, alapértelmezetten `bbb`.
- `--predict <MODE>`: Helyi visszajelzés predikció, elérhető opciók: `always` (alapértelmezett), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Az egyes címcsaládokhoz párhuzamosan kötött UDP portok száma, tartomány `1..=8`, alapértelmezett `4`.
- `--tcp-only`: UDP lyukasztás letiltása, közvetlen megosztott TCP csatorna használata.
- `--timeout <SEC>`: A távoli session PTY-jének visszavonásához szükséges másodpercek nulla szívdobogó és nulla csomag kapcsolat esetén, alapértelmezett `86400`, `0` nem von vissza.
- `--daemon-idle <SEC>`: A sessionok száma nullára csökkenése után a démon kilépéséhez és a szökletek eltávolításához szükséges másodpercek, alapértelmezett `60`, `0` folyamatosan fut.
- `--sock <PATH>`: A helyi felhasználói szintű démon Unix szöklet útvonalának felülírása.
- `--restart`: Felhasználói szintű démon újraindítása; `[user@]host` esetén SSH-n keresztül újraindítja az adott gépet, paraméter nélkül a helyi gépet indítja újra.
- `--direct <ADDR>`: SSH nélkül közvetlen kapcsolat a futó démon UDP/TCP végpontjához.
- `--uuid <HEX>`: 32 bites hexadecimális session kulcs a `--direct`-tel együtt használva.
- `--status`: Helyi démon és sessionok állapotának kiírása; `[user@]host` esetén a távoli állapotot is megjeleníti.
- `--json`: A `--status` vagy `--ls` eredményét JSON formátumban adja ki.
- `--daemon`: Nyíltan háttérben, megosztott portú démon módban indít.
- `--serve-session`: A szándard be- és kimeneten keresztül `MPCTL1` csomag betöltése, egyetlen session átkötése a felhasználói szintű démonra.
- `--ls`: A helyi felhasználói szintű démonban élő sessionok listázása.
- `--attach <ID>`: Helyi él session PTY-jéhez újbóli csatlakozás, 0. csomagtól teljes képernyős szinkron kép; TTY-ben a `Ctrl-^ d` megtartja a távoli sessiont és szétválaszt, a `Ctrl-^ .` megszakítja.
- `--kill <ID>`: Megadott 32 bites hexadecimális session azonosítójú él session leállítása.

### Állapot megtekintése

A `bbb --status` minden folyamat által a futtatási könyvtárba írt verziózott snapshotot olvassa, alapértelmezett `<socket 目录>/bbb-stat/<pid>.stat`, másodpercenként frissít, a folyamat kilépése vagy 30 másodperces kapcsolatvesztés után takarít. Ezért:

- A `--status` és a démon között nincs új IPC üzenet, így nem létezik protokoll-verzió kötődés;
- A démon álmóka vagy a hálózati visszaállítás előtt is olvasható az állapot;
- A snap-shot mérete fix felső határral rendelkezik, az útvonal táblázat max. 32 sort tartalmaz, nem lineárisan bővül az útvonalak számával.

A kimenet három szakaszra oszlik: a `daemon` a figyelő portokat, sessionok számát és az üresjáratos kilépési stratégiát listszeli; a `client` a távoli végét, session időtartamát, fázist, rtt/veszteséget, összesített ad-vegy és útvonalak számát listszeli; a `paths` slot szerinti lane típus, állapot, rtt, veszteség, ablak, úton lévő, összesített ad-vegy és helyi/távoli cím. Terminálban állapot szerinti színezéssel, nem terminálban vagy `--json` esetén sima szöveg vagy JSON.

### Gyenge hálózati helyreállítás

A helyreállítás alapértelmezett módon engedélyezve van, beállítás nem szükséges. A kliens 600 ms csendje után elveszett kapcsolatot állapít meg, és a következő sorrendben állít vissza:

1. Az utolsó ismert jelölt cím újralyukasztása (UDP, 2,5 mp keret);
2. Ugyanakkor közvetlen csatlakozás a távoli vég megosztott TCP portjához, az első sikesebb nyeri;
3. Mindkettő kudarc esetén SSH-n keresztül új betöltés: távoli `--serve-session` elindítása, mindkét fél legfrissebb lyukasztási profilmájának kicserélése, a szerver a kliens új címére újranyit lyukasztást, és az új hivatkozást forró módon adja ugyanahhoz az mpath sessionhoz (uuid változatlan, távoli PTY és folyami állapot megmarad).

Az elveszett kapcsolat alapja a kliens által fogadott csomagok. Az üresjárat sessionok tévesztett megítélésének elkerülése érdekében a démon üresjáratban másodpercenként kényszerített állapot szinkront (PTY) vagy 2 bájt szívdobogót (exec) küld, és azonnal reagál a kliens minden szívdobogójára; csak tényleges kettőirányú csend esetén indul el a helyreállítás. A 3. lépés az SSH normál kimenő TCP-jén újragyezi a jelölt címeket, a szerver azonos uuid-re `CreateSession` idempotens, csak újranyit lyukasztást, nem épít újjá sessiont. Egyetlen helyreállítás összesített kerete 60 mp, kudarc után 2/3/5/8/10 mp backoff-szal próbálkozik újra.

Ha a szerveri session már nem létezik (pl. távoli `--timeout` lejárata vagy démon újraindítása), az új betöltés új sessiont hoz létre, a régi hivatkozás `conv_id`-je már nem egyezik meg, a helyreállítás meghiúsul; ilyenkor a `bbb --restart user@host` tisztítása után csatlakozz újra.

Diagnosztikai kapcsoló (normál használatnál ne állítson be): `BBB_ROAM_TEST_SEC=<mp>` a session megadott másodpercén kényszeres helyreállítást végez; `BBB_ROAM_TEST_SSH_ONLY=1` kihagyja az első két lépést, csak SSH-n keresztül újbóli betöltés.

### Démon és biztonság

- A szöklet könyvtár normalizálása után ellenőrzi a tulajdonost és a `0700` jogosultságot, maga a szöklet `0600`.
- Az első csomag előtt `SO_PEERCRED` (Linux) / `getpeereid` (macOS) alapján leblokkol más UID-s klienst.
- A démon csak azokat a régi szöklethezet veszi át, amelyek pontosan egyeznek a parancssori `--sock` és a saját útvonala között, és ahol a távoli vég már kilépett vagy nem válaszol.
- Linux-on `pidfd_open` + `pidfd_send_signal` használata, az egyéb Unix rendszereken háttérben azonosító újrabizonyítás, kiküszöböli a PID-újrahasznosítás okozta TOCTOU-t.
- PTY bemenet, exec stdin (Unix) és démon kimeneti sorok mind 4 MiB hátsó nyomás felső határral rendelkeznek, elkerülve a blokkolást vagy a teljes rendszer leterhelését.

## Teljesítményteszt részletei

${ ./bench/detail.md }
