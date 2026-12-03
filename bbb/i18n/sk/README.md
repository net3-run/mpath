# Krosplatforémový viacdráhový terminál pre slabé siete

`bbb` je krosplatforémový interaktívny terminál a nástroj na vykonávanie jedno-riadkových príkazov pre slabé siete. Pomocou [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) dokončí bootstrapping SSH ovládacej roviny a automaticky spustí diaľkovú reláciu, cez [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) súčasne skúša pretŕhanie UDP diery a zdieľanú TCP agregáciu na štyroch kanáloch – verejné IPv4 / IPv6, sieť overlay a LAN –, pričom [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) zabezpečuje synchronizáciu stavu, priehľadné odovzdanie štýlu kurzora a lokálnu predikciu stlačenia kláves.

Všetky relácie zdieľajú rovnakú portovú pool pozadového démona. Po prepnutí medzi Wi-Fi a mobilným dátovým pripojením alebo po dočasnej strate spojenia sa diery automaticky pretŕhajú znova a pôvodná relácia sa obnoví, bez nutnosti ukončiť diaľkový terminál alebo znova načítať `tmux`.

## Porovnanie výkonu

${ ./bench/overview.md }

## Inštalácia

Obe strany spúšťajú `bbb` súčasne. Po zostavení v tomto repozitári možno distribučiu konfigurovať podľa `~/.config/action`, alebo kompilovať priamo lokálne:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Použitie

Syntaxa interaktívneho prihlásenia a jedno-riadkových príkazov je rovnaká ako pri `ssh`; pri TTY a diaľkových príkazoch sa PTY podľa konvencií SSH automaticky pridelí alebo preskočí.

```bash
# Interaktívne prihlásenie na diaľkový terminál
bbb user@host

# Vykonanie diaľkového jedno-riadkového príkazu (bez pridelenia PTY)
bbb user@host ls -la

# Vynútené pridelenie PTY pre diaľkový interaktívny program
bbb -t user@host tmux attach

# Priame pripojenie na známy démon port a UUID relácie bez SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Reštart diaľkového démona (spustiť po aktualizácii diaľkového bbb)
bbb --restart user@host

# Reštart len lokálneho démona
bbb --restart

# Zobrazenie stavu procesu bbb, pripojení a pretŕhania diery na lokálnom stroji
bbb --status

# Zároveň zobrazenie stavu diaľkového hostiteľa (jednorazový snapshot cez SSH)
bbb --status user@host

# Strojovo čitateľný výstup
bbb --status --json
```

Ak sa štartovací protokol klienta a diaľkového `bbb` neshodujú, fáza bootstrap priamo oznámi nezhodu verzií – nenastane tiché zostupné behovanie. Po aktualizácii binárnych súborov na oboch stranách použite `bbb --restart user@host`, aby sa diaľkový démon prepnul na nový binárny súbor; reštart ukončí relácie bežiace na tomto démonovi.

### Parametre príkazového riadka

- `-t`, `--tty`: vynúti pridelenie pseudotermínu aj keď je zadaný diaľkový príkaz.
- `-T`, `--no-tty`: zakáže pridelenie pseudotermínu, nesmie sa kombinovať s `-t`.
- `-p`, `--port <PORT>`: prepíše diaľkový SSH port.
- `-i`, `--identity <PATH>`: cesta k SSH súkremému kľúču.
- `--ssh-host-key <POLICY>`: politika SSH kľúča hosta, možnosť `strict`, `accept-new` (predvolené), `no`.
- `--remote-bin <BIN>`: názov spustiteľného súboru `bbb`, ktorý sa diaľkovo spustí cez SSH, predvolene `bbb`.
- `--predict <MODE>`: lokálne predpovedanie odzvu, možnosť `always` (predvolené), `adaptive`, `never`, `experimental`.
- `--ports <N>`: počet súbežne viazaných UDP portov na každú rodinu adries, rozsah `1..=8`, predvolene `4`.
- `--tcp-only`: vypne pretŕhanie UDP diery, priamo používa zdieľaný TCP kanál.
- `--timeout <SEC>`: počet sekúnd bez heartbeat aj dátových paketov, po ktorých sa uvoľní PTY diaľkovej relácie, predvolene `86400`, `0` nevyzvoláva.
- `--daemon-idle <SEC>`: počet sekúnd od nulovania počtu relácií, po ktorých démon končí a odstráni socket, predvolene `60`, `0` beží trvalo.
- `--sock <PATH>`: prepíše cestu Unix socketu lokálneho démona na úrovni používateľa.
- `--restart`: reštart démona na úrovni používateľa; s `[user@]host` reštartuje daný host cez SSH, bez reštartuje lokálny stroj.
- `--direct <ADDR>`: priame pripojenie na UDP/TCP koncový bod bežiaceho démona, bez SSH.
- `--uuid <HEX>`: 32-hexdecimálne kľúč relácie, používa sa s `--direct`.
- `--status`: vypíše stav lokálneho démona a relácií; s `[user@]host` aj diaľkový stav.
- `--json`: výstup `--status` alebo `--ls` v tvare JSON.
- `--daemon`: explicitný štart v režime pozadového démona so zdieľanými portmi.
- `--serve-session`: bootstrapping rámcov `MPCTL1` cez štandardný vstup/výstup, zverí jednu reláciu démonovi na úrovni používateľa.
- `--ls`: vypíše aktívne relácie v lokálnom démonovi na úrovni používateľa.
- `--attach <ID>`: znovupripojenie na PTY aktívnej lokálnej relácie, synchronizácia celého obrazovky od rámu 0; v TTY `Ctrl-^ d` zachová diaľkovú reláciu a oddelí, `Ctrl-^ .` odpojí.
- `--kill <ID>`: ukončí aktívnu reláciu s daným 32-hexdecimálnym ID relácie.

### Zobrazenie stavu

`bbb --status` číta verziované snímky, ktoré každý proces zapisuje do prevádzkového adresára, predvolene `<socket 目录>/bbb-stat/<pid>.stat`, obnovené každú sekundu; po ukončení procesu alebo 30-sekundovej strate spojenia sa vyčistia. Preto:

- medzi `--status` a démonom nepribúdajú nové IPC správy, a teda neexistuje verzijné spájanie protokolu;
- stav je čitateľný aj vtedy, keď démon visí, alebo pred obnovením siete;
- veľkosť snímky má pevný strop, tabuľka dráh má maximum 32 položiek a nerastie lineárne s počtom dráh.

Výstup má tri sekcie: `daemon` uvádza porty v počúvaní, počet relácií a stratégiu ukončenia pri nečinnosti; `client` uvádza protistranu, dĺžku relácie, fázu, RTT/stratu paketov, kumulatívny príjem a odoslanie a počet dráh; `paths` podľa slotu uvádza typ lane, stav, RTT, stratu paketov, okno, v tranzite, kumulatívny príjem a odoslanie a adresy lokálnej a protislanej strany. V termináli sa farbia podľa stavu; mimo terminálu alebo s `--json` sa výstup vykoná ako čistý text alebo JSON.

### Obnova pri slabom pripojení

Obnova je predvolene zapnutá, nevyžaduje konfiguráciu. Klient po 600 ms ticha označí stratu spojenia a obnova prebieha v tomto poradí:

1. znovupretŕhanie diery s najnovšou známou kandidátnou adresou (UDP, rozpočet 2,5 s);
2. súčasné priame pripojenie na zdieľaný TCP port protistrany, vyhráva ten, kto sa napojí ako prvý;
3. Ak obe zlyhajú, znovubootstrapping cez SSH: spustenie diaľkového `--serve-session`, výmena najnovších profilov pretŕhania diery medzi obe strany, server pretŕha dieru na novú adresu klienta a nový link sa naživo prida do rovnakej mpath relácie (uuid sa nemení, diaľková PTY a stav toku sa zachovávajú).

Kritériom na určenie straty spojenia sú správy prijaté klientom. Aby sa predišlo falošnému odhaleniu nečinných relácií, démon pri nečinnosti každú sekundu vynúteno odosiela synchronizáciu stavu (PTY) alebo 2-bajtové heartbeat (exec) a okamžite odpovedá na každý heartbeat klienta; do obnovy vstupuje len pri skutočnom obojsmernom tichu. Krok 3 využíva bežné odídené TCP spojenie SSH na znovupregotovanie kandidátnej adresy; serverová `CreateSession` so rovnakým uuid je idempotentná – len pretŕha diery znova, reláciu nevytvára odznova. Celkový rozpočet jednej obnovy je 60 s, po zlyhaní sa opaková s backoff 2/3/5/8/10 s.

Ak relácia na serveri už neexistuje (napr. vypršal diaľkový `--timeout` alebo sa démon reštartoval), znovubootstrapping vytvorí novú reláciu, `conv_id` starého linku už nezodpovedá a obnova zlyhá; v takom prípade použite `bbb --restart user@host` na vyčistenie a prepojovanie.

Diagnostické prepínače (pri bežnom používaní nenastavujte): `BBB_ROAM_TEST_SEC=<s>` vynúti jednu obnovu v danej sekunde relácie; `BBB_ROAM_TEST_SSH_ONLY=1` preskočí prvé dva kroky a prejde iba na znovubootstrapping cez SSH.

### Démon a bezpečnosť

- Adresár socketov sa normalizuje a overí sa jeho vlastník a oprávnenia `0700`; samotný socket má `0600`.
- Pred prvým paketom sa blokujú klienti s iným UID pomocou `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Démon preberá len zastaralé sokety, ktoré presne zodpovedajú `--sock` z príkazového riadka a vlastnej cesty, pričom protistrana už skončila alebo neodzýva.
- Na Linuxe sa používajú `pidfd_open` + `pidfd_send_signal`, na ostatných Unixových systémoch sa identita znova overuje na pozadí, čím sa eliminuje TOCTOU spôsobené opakovým pridelením PID.
- Vstup PTY, stdin execu (Unix) a výstupná fronta démona majú spoločný backpressure limit 4 MiB, aby sa predišlo blokovaniu alebo spomaleniu celého stroja.

## Detaily merania výkonu

${ ./bench/detail.md }
