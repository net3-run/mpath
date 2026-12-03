# Křížplatformový vícestový terminál pro slabé sítě

`bbb` je křížplatformový interaktivní terminál a nástroj pro provádění jednořádkových příkazů ve slabých sítích. Pomocí [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) dokončí bootstrap ovládací roviny SSH a automaticky spustí vzdálené relace, skrze [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) zároveň zkouší čtyřkanálové UDP propichování pro veřejné IPv4 / IPv6, overlay síť a LAN a sdílenou TCP agregaci, [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) poskytuje synchronizaci stavu, průchod stylu kurzoru a predikci lokálních kláves.

Všechny relace sdílejí stejný pool portů pozadíového démonu. Po přepnutí mezi Wi-Fi a mobilním datem nebo dočasném přerušení připojení se automaticky provede nové propichování a obnovení původní relace, není třeba ukončovat vzdálený terminál ani znovu načítat `tmux`.

## Srovnání výkonu

${ ./bench/overview.md }

## Instalace

Na obou koncích spustěte současně `bbb`. Po sestavení z tohoto úložiště lze distribuovat podle konfigurace `~/.config/action`, nebo sestavíte přímo lokálně:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Použití

Syntaxe interaktivního přihlášení a jednořádkových příkazů je stejná jako u `ssh`; při narazení na TTY a vzdálený příkaz se PTY přiřadí nebo přeskočí podle SSH konvencí.

```bash
# Interaktivní přihlášení ke vzdálenému terminálu
bbb user@host

# Vzdálené jednořádkové příkazy (nepřiřazuje PTY)
bbb user@host ls -la

# Vynucené přiřazení PTY pro vstup do vzdáleného interaktivního programu
bbb -t user@host tmux attach

# Přímé připojení na známý port démonu a UUID relace bez SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Restart vzdáleného démonu (provede se po aktualizaci vzdáleného bbb)
bbb --restart user@host

# Restart pouze lokálního démonu
bbb --restart

# Zobrazení stavu procesu bbb, připojení a propichování na tomto stroji
bbb --status

# Zároveň zobrazení stavu vzdáleného hosta (jednorázový snapshot přes SSH)
bbb --status user@host

# Strojově čitelný výstup
bbb --status --json
```

Když se bootstrapové protokoly klienta a vzdáleného `bbb` neshodují, v bootstrapové fázi se přímo nahlaste neshoda verzí, nedojde k tichému snížení. Po aktualizaci binárních souborů na obou koncích použijte `bbb --restart user@host`, aby vzdálený démon přešel na nový binární soubor; restart ukončí relace běžící na daném démonu.

### Parametry příkazového řádku

- `-t`, `--tty`: Vynutí přiřazení pseudo-terminalu i když je zadán vzdálený příkaz.
- `-T`, `--no-tty`: Zakáže přiřazení pseudo-terminalu, nelze použít současně s `-t`.
- `-p`, `--port <PORT>`: Překryje vzdálený SSH port.
- `-i`, `--identity <PATH>`: Určí cestu k privátnímu SSH klíči.
- `--ssh-host-key <POLICY>`: Politika SSH hostitelského klíče, možnosti `strict`, `accept-new` (výchozí), `no`.
- `--remote-bin <BIN>`: Název vzdáleného spustitelného souboru `bbb` spouštěného přes SSH, výchozí hodnota `bbb`.
- `--predict <MODE>`: Lokální predikce echo, možnosti `always` (výchozí), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Počet UDP portů vazovaných současně na každou adresní rodinu, rozsah `1..=8`, výchozí `4`.
- `--tcp-only`: Zakáže UDP propichování, použije přímo sdílený TCP kanál.
- `--timeout <SEC>`: Počet sekund po absenci srdečního tepu i datových pakétů, po nichž se zruší PTY vzdálené relace, výchozí `86400`, `0` nezruší.
- `--daemon-idle <SEC>`: Počet sekund po klesnutí počtu relací na nulu, po nichž démon ukončí a odstraní sokety, výchozí `60`, `0` znamená trvalý běh.
- `--sock <PATH>`: Překryje cestu k Unixovému socketu lokálního uživatelského démonu.
- `--restart`: Restart uživatelského démonu; s `[user@]host` restartuje daný host přes SSH, bez něj restartuje lokálně.
- `--direct <ADDR>`: Bez SSH, přímé připojení k UDP/TCP koncovému bodu běžícího démonu.
- `--uuid <HEX>`: 32místný hexadecimální klíč relace, používá se s `--direct`.
- `--status`: Výpis stavu lokálního démonu a relací; s `[user@]host` také výpis vzdáleného stavu.
- `--json`: Výpis výsledků `--status` nebo `--ls` ve formátu JSON.
- `--daemon`: Výslovně spustit v režimu pozadíového démonu se sdílenými porty.
- `--serve-session`: Provést bootstrap `MPCTL1` rámu přes standardní vstup/výstup, svěřit jednorázovou relaci uživatelskému démonu.
- `--ls`: Vypsat živé relace v lokálním uživatelském démonu.
- `--attach <ID>`: Opět připojit k PTY živé lokální relace a synchronizovat obrazovku od rámu 0; v TTY lze použít `Ctrl-^ d` pro udržení vzdálené relace a oddělení, `Ctrl-^ .` pro odpojení.
- `--kill <ID>`: Ukončit živou relaci se zadaným 32místným hexadecimálním ID relace.

### Kontrola stavu

`bbb --status` čte verzovaný snímek zapsaný každým procesem do pracovního adresáře, výchozí `<socket 目录>/bbb-stat/<pid>.stat`, obnovuje se každou sekundu, po ukončení procesu nebo 30 s ztráty kontaktu se uklidí. Proto:

- `--status` a démon mezi sebou nemají nové IPC zprávy, tedy neexistuje vazba na verzi protokolu;
- stav lze číst i před falešnou smrtí démonu nebo obnovou sítě;
- velikost snímků má pevnou horní hranici, tabulka cest maximálně 32 položek, neroste lineárně s počtem cest.

Výstup se dělí na tři sekce: `daemon` vypisuje naslouchající porty, počet relací a politiku ukončení při nečinnosti; `client` vypisuje protější stranu, délku relace, fázi, rtt/ztráty, kumulativní odeslané/přijaté a počet cest; `paths` vypisuje dle slotu typ lane, stav, rtt, ztráty, okno, in-flight, kumulativní odeslané/přijaté a adresu lokální/protější strany. V terminálu se zbarvuje podle stavu, mimo terminál nebo s `--json` se vypisuje prostý text nebo JSON.

### Obnova při slabé síti

Obnova je výchozí, nepotřebuje konfiguraci. Ticho klienta po 600 ms se považuje za ztrátu kontaktu, obnova probíhá v tomto pořadí:

1. Propichování s nejnovějším známým kandidátským adrese (UDP, rozpočet 2,5 s);
2. Zároveň přímé připojení ke sdílenému TCP portu protější strany, výhra prvního úspěšného;
3. Obě selžou, obnovení přes SSH: spustit vzdálené `--serve-session`, vyměnit nejnovější profily propichování obou stran, server znovu propíchne na novou adresu klienta a nové spojení horko připojí do téže mpath relace (uuid se nemění, vzdálená PTY a stav proudu se zachovají).

Základem pro určení ztráty kontaktu jsou pakety přijaté klientem. Aby se předešlo chybnému určení nečinné relace, démon při nečinnosti každou sekundu vynucuje synchronizaci stavu (PTY) nebo 2bajtový srdeční tep (exec) a okamžitě reaguje na každý srdeční tep klienta; obnova se spouští jen při skutečném obousměrném tichu. Krok 3 využívá běžný odchozí TCP k novému vyjednávání kandidátských adres, `CreateSession` na serveru pro stejné uuid je idempotentní – pouze znovu propíchne, relaci nevytváří znovu. Celkový rozpočet jedné obnovy je 60 s, po selhání se opakuje s odstupem 2/3/5/8/10 s.

Když už relace na serveru neexistuje (např. vypršel vzdálený `--timeout` nebo se démon restartoval), nový bootstrap vytvoří novou relaci, `conv_id` staré spojení už nesedí, obnova selže; v tomto případě použijte `bbb --restart user@host` pro úklid a znovupřipojení.

Diagnostické přepínače (při normálním použití nenastavovat): `BBB_ROAM_TEST_SEC=<sekundy>` vynutí jednu obnovu, když relace dosáhne daného počtu sekund; `BBB_ROAM_TEST_SSH_ONLY=1` přeskočí první dva kroky a použije pouze SSH přebotstrap.

### Démon a zabezpečení

- Po normalizaci socketového adresáře se ověří vlastník a oprávnění `0700`, samotný socket má `0600`.
- Před prvním paketem se pomocí `SO_PEERCRED` (Linux) / `getpeereid` (macOS) blokuje klienti s jiným UID.
- Démon převezme pouze staré sockety přesně odpovídající cestě z `--sock` a vlastní cestě, kde protější strana již ukončila nebo neodpovídá.
- Linux používá `pidfd_open` + `pidfd_send_signal`, ostatní Unixy znovu ověřují identitu v pozadí, eliminace TOCTOU při opětovném použití PID.
- Vstup PTY, stdin exec (Unix) a výstupní fronta démonu mají všechny limit zpětného tlaku 4 MiB, aby se předešlo blokování nebo zpomalení celého stroje.

## Detaily evaluace výkonu

${ ./bench/detail.md }
