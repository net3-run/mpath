# Krozplatni višeputni terminal za slabe mreže

`bbb` je krozplatni interaktivni terminal za mreže s lošim uvjetima i alat za izvršavanje jednovrstičnih naredbi. Koristi [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) za pokretanje SSH kontrolnog plana i automatsko pokretanje udaljene sesije, putem [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) istovremeno pokušava javni IPv4 / IPv6, pokrivačku mrežu i LAN – četverokanalno UDP otkucavanje i zajednički TCP agregat, a [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) osigurava sinkronizaciju stanja, prozirno proslijeđivanje stila kursora i lokalnu predikciju tipkovnih udaraca.

Sve sesije dijele isti pozadinski pool portova demon procesa. Nakon prebacivanja između Wi-Fi i mobilne mreže ili privremenog gubitka veze, automatski se ponovno otkucava i obnavlja originalna sesija, bez izlaska iz udaljenog terminala ili ponovnog učitavanja `tmux`.

## Usporedba performansi

${ ./bench/overview.md }

## Instalacija

Na obje strane istovremeno pokrenite `bbb`. Nakon izgradnje iz ovog repozitorija distribuciju možete konfigurirati putem `~/.config/action`, ili se izravno lokalno kompilirati:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Korištenje

Sintaksa za interaktivnu prijavu i jednovrstične naredbe odgovara `ssh`; kod TTY i udaljenih naredbi PTY se automatski dodjeljuje ili preskaše prema SSH ugovorima.

```bash
# Interaktivna prijava udaljenom terminalu
bbb user@host

# Izvršavanje udaljene jednovrstične naredbe (bez dodjele PTY)
bbb user@host ls -la

# Prisilno dodijeli PTY za ulazak u udaljeni interaktivni program
bbb -t user@host tmux attach

# Izravna poveznica na poznati port i UUID sesije demon procesa, bez SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Ponovno pokretanje udaljenog demon procesa (izvršiti nakon nadogradnje udaljenog bbb)
bbb --restart user@host

# Samo ponovno pokretanje lokalnog demon procesa
bbb --restart

# Pregled lokalnih bbb procesa, veza i otkucavanja
bbb --status

# Istovremeno pregled stanja udaljenog poslužitelja (jedan snapshot preko SSH)
bbb --status user@host

# Strojno čitljiv izlaz
bbb --status --json
```

Kada protokol pokretanja klijenta i udaljenog `bbb` nisu usklađeni, u fazi pokretanja se izravno prijavljuje neusklađenost verzija, bez tihog smanjenja. Nakon nadogradnje binarnih datoteka na obje strane, koristite `bbb --restart user@host` da udaljeni demon proces prebaci na novi binarni; ponovno pokretanje će završiti sesije u tijeku na tom demon procesu.

### Parametri komandne linije

- `-t`, `--tty`: Prisilno dodijeli pseudo-terminal čak i ako je navedena udaljena naredba.
- `-T`, `--no-tty`: Onemogući dodjelu pseudo-terminala, ne može se koristiti s `-t`.
- `-p`, `--port <PORT>`: Prepiši udaljeni SSH port.
- `-i`, `--identity <PATH>`: Navedi put do SSH privatnog ključa.
- `--ssh-host-key <POLICY>`: SSH politika poslužiteljskog ključa, opcije `strict`, `accept-new` (zadano), `no`.
- `--remote-bin <BIN>`: Ime izvršne datoteke `bbb` koju udaljeni kraj pokreće putem SSH, zadano `bbb`.
- `--predict <MODE>`: Lokalna prediktivna ekranska reprodukcija, opcije `always` (zadano), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Broj UDP portova koji se istovremeno vezuju po adresnoj obitelji, raspon `1..=8`, zadano `4`.
- `--tcp-only`: Onemogući UDP otkucavanje, izravno koristi zajednički TCP kanal.
- `--timeout <SEC>`: Sekunde nakon kojih se PTY udaljene sesije oporavi nakon nultih srčanih udaraca i nultih paketa, zadano `86400`, `0` ne oporavlja.
- `--daemon-idle <SEC>`: Sekunde nakon kojih demon proces izlazi i uklanja soket kad broj sesija padne na nulu, zadano `60`, `0` trajno.
- `--sock <PATH>`: Prepiši put lokalnog Unix soketa korisničke razine demon procesa.
- `--restart`: Ponovno pokreni korisničku razinu demon procesa; s `[user@]host` putem SSH ponovno pokreće taj poslužitelj, bez njega ponovno pokreće lokalno.
- `--direct <ADDR>`: Bez SSH, izravno se poveži na UDP/TCP krajnju točku pokrenutog demon procesa.
- `--uuid <HEX>`: 32-znakni heksadecimalni ključ sesije za upotrebu s `--direct`.
- `--status`: Ispisuje lokalno stanje demon procesa i sesije; s `[user@]host` također ispisuje udaljeno stanje.
- `--json`: Ispisuje rezultate `--status` ili `--ls` u JSON formatu.
- `--daemon`: Ispisno pokrene u pozadinskom načinu zajedničkog porta demon procesa.
- `--serve-session`: Pokreće `MPCTL1` okvir pokretanja putem standardnog ulaza/izlaza, predaje jedнокratnu sesiju korisničkoj razini demon procesa.
- `--ls`: Popisuje aktivne sesije u lokalnom korisničkoj razini demon procesu.
- `--attach <ID>`: Ponovno se poveži na aktivnu lokalnu sesiju PTY i sinkroniziraj puni ekran od okvira 0; u TTY možete koristiti `Ctrl-^ d` da sačuvate udaljenu sesiju i odvojite se, `Ctrl-^ .` da prekineš.
- `--kill <ID>`: Završi aktivnu sesiju s navedenim 32-znaknim heksadecimalnim ID sesije.

### Pregled stanja

`bbb --status` čita verzionirani snapshot koji svaki proces zapisuje u radni direktorij, zadano `<socket 目录>/bbb-stat/<pid>.stat`, osvježava se svake sekunde, a proces se čisti nakon izlaska ili gubitka veze 30 sekundi. Zbog toga:

- `--status` i demon proces nemaju nove IPC poruke, dakle ne postoji sprega verzije protokola;
- Stanje se može čitati i dok je demon proces u zamrznutom stanju ili prije oporavka mreže;
- Snapshot ima fiksni gornji limit, tablica putova ima najviše 32 zapisa, ne raste linearno s brojem putova.

Izlaz je podijeljen u tri dijela: `daemon` nudi slušane portove, broj sesija i strategiju izlaza u mirovanju; `client` nudi suprotnu stranu, trajanje sesije, fazu, rtt/gubitak, kumulativni prima/odjava i broj putova; `paths` po slotu nudi tip lane, stanje, rtt, gubitak, prozor, u tijeku, kumulativni prima/odjava te lokalnu/suprotnu adresu. U terminalu se boji po stanju, izvan terminala ili s `--json` ispisuje se čisti tekst ili JSON.

### Oporavak slabe mreže

Oporavak je zadano uključen, ne zahtijeva konfiguraciju. Klijent tiho 600 ms se procijeni kao gubitak veze, oporavak se izvršava u sljedećem redoslijedu:

1. Ponovno otkucavanje s najpoznatijom kandidatskom adresom (UDP, budžet 2,5 s);
2. Istovremeno izravno spajanje na suprotan zajednički TCP port, onaj koji prvi uspije pobijeda;
3. Ako oba ne uspiju, ponovno pokretanje putem SSH: pokretanje udaljenog `--serve-session`, razmjena najnovijih otkucavanja profila s obje strane, poslužitelj ponovno otkucava klijenta na novu adresu i topla dodaje novi link u istu mpath sesiju (uuid se ne mijenja, udaljeni PTY i protok stanja se čuvaju).

Osnova za procjenu gubitka veze su poruke koje klijent prima. Da se izbjegne lažna procjena mirovanja, demon proces u mirovanju svake sekunde prisilno šalje sinkronizaciju stanja (PTY) ili 2-bajt srce (exec) i odmah odgovara svakom srčanu udarcu klijenta; tek pravo dvosmjerno tišine ulazi u oporavak. Korak 3 ovisi o običnom izlaznom TCP SSH za ponovnu pregovoru kandidatskih adresa, poslužitelj je idempotentan za `CreateSession` s istim uuid, samo ponovno otkucava, ne gradi sesiju. Ukupni budžet jednog oporavka 60 s, nakon neuspjeha ponavlja s povlačenjem 2/3/5/8/10 s.

Kada sesija poslužitelja više ne postoji (npr. udaljeni `--timeout` istekao ili demon proces ponovno pokrenut), ponovno pokretanje će stvoriti novu sesiju, stari `conv_id` više ne odgovara, oporavak ne uspije; tada koristite `bbb --restart user@host` za čišćenje i ponovno povezivanje.

Dijagnostički prekidači (ne postavljati u normalnoj upotrebi): `BBB_ROAM_TEST_SEC=<sek>` prisilno izvršava oporavak kad sesija dosegne taj broj sekundi; `BBB_ROAM_TEST_SSH_ONLY=1` preskače prva dva koraka, samo koristi SSH ponovno pokretanje.

### Demon proces i sigurnost

- Nakon normalizacije direktorija soketa, provjerava se vlasnik i `0700` ovlasti, sam soket je `0600`.
- Prije prvog paketa se po `SO_PEERCRED` (Linux) / `getpeereid` (macOS) presretne klijenti s drugim UID.
- Demon proces samo preuzima komandne linije `--sock` i točno odgovarajuće vlastite putove te zastarjele sokete čija je suprotna strana izašla ili ne odgovara.
- Linux koristi `pidfd_open` + `pidfd_send_signal`, ostale Unix u pozadini ponovno provjeravaju identitet, eliminišući TOCTOU uzrokovano ponovnom upotrebom PID.
- PTY ulaz, exec stdin (Unix) i izlazna reda demon procesa imaju 4 MiB back-pressure gornju granicu, izbjegavajući blokiranje ili opterećenje cijelog sustava.

## Detalji evaluacije performansi

${ ./bench/detail.md }
