# Arhitektura večpotnega večnosilnega prenosa

`mpath` je samostojen večpotni prenosni protokolni stik, zasnovan za vozla z visokim zamikom, visoko stopnjo izgube paketov in šibko izračunsko zmogljivostjo na medplatformnih okoljih. S pomočjo `hio` zagotavlja enotno asinhrono gonilo na podlagi dokončanosti/pripravljenosti ter brezkopirno blazino medpomnilnika, s čimer razdvoji vzpostavljanje kontrolne plasti, proboj NAT-ov, pošiljanje in prejemanje prek več nosilcev ter regulacijo kongestije po tokovih v modularno vgrajljivo družino paketov crate.

## Meje modulov in topologija odvisnosti

```mermaid
flowchart TD
  App["Zgornje ravni aplikacije ali virtualno omrežje"] --> Boot["mpath-boot (dvojni stev 4-kanalni proboj, STUN, hkratno odpiranje in ponovna uporaba TCP)"]
  Msync["msync (večpotni diferencialni sinhronizacijski pogon in ukazna vrstica)"] --> Boot
  Bbb["bbb (medplatformni večpotni terminal za šibke omrežja, lokalna predikcija in neopazno ponovno povezovanje)"] --> Boot
  Bbb --> BbbTerm["bbb-term (čisti končni avtomat za VT razlaganje, diferencialna sinhronizacija in lokalna predikcija)"]
  Boot --> Hio["mpath-hio (brezkopirno hio gonilo, UDP/TCP nosilci in sestavna plast)"]
  Boot --> Obfs["mpath-obfs (pretakanje tokov na podlagi ihash in demultiplekacija sesij O(1))"]
  Boot --> Punch["mpath-punch (strategija probija za dvojni stev, DualStackProfile in usklajevalec)"]
  Boot --> PubIp["mpath-pubip (dvojni stev javno omrežno zagon, BT IPv6 DHT in omrežno poslušanje)"]
  Boot --> Ssh["mpath-ssh (nivno hio SSHv2 kontrolni kanal)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (večvirno DoH reševanje in filtriranje proti zastrupitvi)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O večpotni končni avtomat)"]
  Hio --> Ctl["mpath-ctl (kontrolni zagon in enotno usmerjanje)"]
  Hio --> Punch
  Hio --> Link["mpath-link (naslov povezave in AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion in večstrategijska statična enumeracija)"]

  Sim["mpath-sim (publish=false diskretna omrežna simulacija in ponovna uporaba relaja)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Usklajevanje kontrolne plasti in postopek proboja

`mpath-ctl` je odvisna le od `mpath-codec` in `thiserror`, ni povezana s kategorizacijo NAT, strategijo proboja ali podatkovno plastjo. Različni signali se izolirano usmerjajo v ločenem prostoru prek enotne ovojne poruke `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: Inicializacija sesije in pogajanje o večpotnih meta podatih
- `0x0100..=0x01FF`: Izmenjava profilov sposobnosti proboja in dvosmerno usklajevanje proti trkovem
- `0x0200..=0x02FF`: Signaling za sodelovanjski proboj Cone UDP prek večih portov
- `0x0300..=0x03FF`: Signaling za predikcijo portov simetričnega NAT in frekvenčno proboj
- `0x0400..=0x04FF`: Signaling za hkratno odpiranje TCP
- `0x8000..=0xFFFF`: Privzeto nadzorstvo nadgradnje zgornje ravni poslovanja

```mermaid
sequenceDiagram
  participant A as Vozel A (mpath-hio / simulacija)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Vozel B

  A->>Ctl: Vzpostavi kontrolni kanal (SSH stdio / relaj / neposredno)
  Ctl-->>B: Vzpostavi dvosmerno zanesljiv kontrolni kanal
  Note over A,B: Režalna pot pripravljena, sesija lahko vzpostavljena brez čakanja prek RelayLink

  par Faza 1: Izmenjava profilov in dodelitev vlog (0x0100)
    A->>B: PunchProfile (NatType, kandidati naslovi, local_nonce)
    B->>A: PunchProfile (NatType, kandidati naslovi, remote_nonce)
  end
  Note over A,B: Ko obe strani hkrati probitata, se brezstanjno odprti trk s primerjavo local_nonce > remote_nonce

  alt Pogoj za neposredno povezavo je izpolnjen
    Note over A,B: Strategija izbrana po matriki 9x9 NAT (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate sodelovno časovno usklajen signal
    B-->>A: PunchStrategy::respond odgovori in veže lokalni soket
    A<-->B: Hkraten sondiranje s samim ročkom in preverjanje PunchPacket
    Note over A,B: Brez preklapanja fd – predaja Vec<PunchedPath> v mpath-core večpotno agregacijo
  else Simetrična stena blokira ali pot se umakne zaradi čakanja
    Note over A,B: Vstop v umik in zaščito črne liste, ohranjanje RelayLink kot reševalne poti
  end
```

## Asinhrono in brezkopirno načrtovanje

- Prenos lastništva na podlagi dokončanosti: `AsyncLink<B: OwnedBuf>` s pomočjo `send_to(dst, buf)` in `recv_from(buf)` vrne lastništvo blazine po isti poti, kar skupaj s `SlabPage` in `LocalSlabPool` doseže stabilno stanje brez alokacije na kopu; na Linuxu samodejno omogoči `UDP_SEGMENT` v prtljagah, na Windowsu in macOS pa teče brez zaporedja.
- Ločenost kontrolne in podatkovne plasti: `ControlBootstrap` in `ControlChannel` sta odgovorna le za začetno signalno vzpostavljanje in nezvezano porazdeljevanje porok, prilagojena SSH stdio, relaju, privzeti prenos ali neposrednemu zagonu.
- Simetrično vgrajljivo proboj: `PunchStrategy<B, H>` enotno obdela aktivno stran `initiate` in pasivno stran `respond`; strategije Cone, Sym (vključno z EasyTier 84/25 vezniško napovedjo in popolnoma cikličnim LCG portnim pršilom) ter hkratno odpiranje TCP so združene v `mpath-punch`; `DualStackProfile` hkrati konkurenčno tekmuje po štirih ločenih kanalih: javni IPv4, javni IPv6, overlay/lan IPv4 (Tailscale / LAN) in overlay IPv6 – prva uspešna zadetka vzpostavi sesijo, preostali kanali pa se online topo agregirajo prek `HioMpPathAdder`; MTU poti se ločeno zaznava s skupino IPv4 `1340->1472 B` in IPv6/overlay `1200->1452 B`, v kombinaciji z zaščito `dont_frag_ok`, `EMSGSIZE` zero-RTT omejitvijo zgornje meje ter zaznavo črnih lukenj mešanih tokov za po potrebi znižano ponovno zaznavo.
- Asinhrono, neblokirajoče večpote in po-tečajsko zastojsko urnarjenje: vsako blokirajočo pot asinhrono izprazni ločen TX nalog, s čimer se odprvi blokiranje glave vrste počasne poti; `StreamClass` za pretok visoke pretočnosti in po-zahtevo dodeli `Highspeed` (odklapanje zamudnega gradienča od naključnega izpusta paketa, adaptivno odklepanje ponovnega raziskovanja s trTCM omejitvijo pretoka), za ozadno sinhronizacijsko pretok pa `Smooth`, v kombinaciji z ECF/BLEST heterogenim RTT urnarjenjem za preprečevanje zastojev zaradi prerasporejanja pri mešanem delovanju javnega omrežja in nizko-zamudnega tunela; TCP podpote, ki opredbujejo `RELIABLE_STREAM`, preskokejo ponovni prenos na ravni paketa in sekundarno zastojsko kontrolo.

## Izbor omrežne simulacije in vgrajeni okvir

Primerjava pogostih omrežnih simulacijskih rešitev v Rustu:

| \| Rešitev                  | Mehanizem delovanja                                                                 | Uporabna plast                                    | Usklajenost s `hio` in prenosnim končnim avtomatom                                                                                  |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| \| `bach`                   | Deterministična virtualna ura in sestavljive vrste                                  | UDP / QUIC protokolni stik                        | Najbližja konceptu, a ne nativno podpira `AsyncLink<OwnedBuf>` in večpotno NAT matriko                                              |
| \| `turmoil`                | Presni `tokio::net` in injicira zamik ter izgubo                                    | Tokio distribuirane storitve                      | Povezljiv na `tokio`, neustrezen za sans-I/O in `hio`                                                                               |
| \| `madsim`                 | Nadomesti Tokio gonilo in ugrabiti uro ter naključni vir                            | Tokio klaster deterministično testiranje          | Močno vezan na `tokio`, uvede hudo runtime odvisnost                                                                                |
| \| `Linkem`                 | Linux `netns` in jedrski `netem` virtualni mrežni kartici                           | Linux resnično binarno črno-pokritje              | Odvisen od Linux korenovših dovoljenj, ni mogoče lokalno na macOS reproducirati na milisekundni ravni                               |
| \| [mpath-sim](./mpath-sim) | Deterministična diskretna dogodkovna ura, `LinkProfile` in 9-z stanje virtualni NAT | Jedro protokola, stroje za proboj in `hio` gonilo | Brez zunanjih runtime odvisnosti, omogoča milisekundno reproduciranje WAN izgube, ISP token-bucket omejevanja in NAT proboja v 10 s |

Simulacijski paket ima v `Cargo.toml` nastavljeno `publish = false`; težave se najprej offline reproducirajo in odpravljajo v [mpath-sim](./mpath-sim), nato pa se izvede večstreljavno javno omrežno testiranje.

## Seznam modulov

Delovna prostora vsebuje 17 visoko koherentnih paketov, z celovito izključitvijo `Arc` / `Mutex` / atomskih spremenljivk in popolnim `ihash` statičnim nadzorom:

### Osnovni vmesniki in plasti protokolov

- [mpath-codec](./mpath-codec): Binarni kodek, definira `Reader`, `Writer`, `Encode` in `Decode`.
- [mpath-link](./mpath-link): Model naslovov povezav in zmoglostnih bitov brez runtime odvisnosti, definira brezkopirni asinhroni `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Razdvojena abstrakcija kontrolnega vzpostavljanja in signalnega kanala, definira `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` in domenski `ControlMsg`.
- [mpath-doh](./mpath-doh): Večvirno RFC 8484 DoH reševalnik na podlagi `hio`, vgrajene domače in tuje zagon IP belopolze, hedge tekmovanje in filtriranje zastrupitve.
- [mpath-nat](./mpath-nat): 9-z stanje `NatType` model, RFC 5389 STUN kodek, `NatClassifier` ter brezstanjni kodek NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): Dvojni stev javno omrežno zaznavanje IPv4 / IPv6, overlay (Tailscale/WireGuard) ločena izčrpanja naslovov, BT IPv6 Mainline DHT (BEP 32 / BEP 42) in visokošolske zrcalne hladne zagoni, medplatformni poslušalci prekinitev ter medjedrska SPSC blazina.
- [mpath-obfs](./mpath-obfs): Podpira hitri `ihash` pretakanjski glava (20 B) in eno-prohodni strojni `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 B), v kombinaciji s `O(1)` demultiplekacijo sesij in `2048`-bitnim drselnim oknom proti ponovnemu predajanju.

### Kontrola kongestije, jedro, proboj in gonilna plast

- [mpath-cc](./mpath-cc): Večstrategijski statično enumirani kongestijski kontrolni pogon (`Congestion` dvigne skupni `CoreState`, obsega strategije `Highspeed`, `Smooth`, `Balanced`, `Fixed` in termostalni preklap).
- [mpath-core](./mpath-core): Čisti sans-I/O večpotni ARQ končni avtomat, zagotavlja samostojni prostorski paketni oštevilčenje, `FlightRing` stalne dolžine krožno sledenje v-teku, drselni bitni zemljevid `RecvBitmap`, preklopotni 64-bit `SNACK`, `ACK_FREQUENCY` zmanjšanje frekvence, `SkipSeq` upokojitev, `RELIABLE_STREAM` obhodna pot, mikro-redundantno kloniranje repnega paketa in `on_datagram_bytes` brezkopirni prejemni pot.
- [mpath-punch](./mpath-punch): Dvojni stev konkurenčno usklajevanje proboja in večstrategijska implementacija, vgrajeni `DualStackProfile`, `PunchCoordinator` ter strategije Cone UDP (`0x0200`), simetrični NAT predikcijsko frekvenčno proboj (`0x0300`) in hkratno odpiranje TCP (`0x0400`).
- [mpath-hio](./mpath-hio): enojedrno jedro brez kopiranja, asinhrono izvedbeno okolje in prenosni nosilec na osnovi `hio`; ponuja `SlabPage`, `LocalSlabPool`, skupno pošiljanje in prejem, odsluženje `UDP_SEGMENT` / `ECN_ECT0`, 4-ravenski bitmapni `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, dinamično toplotno dodajanje poti s `HioMpPathAdder` ter povrnitev slotov mrtvih poti in `MpShardHandle`.
- [mpath-boot](./mpath-boot): Ponovno uporabljiv dvojni stev 4-kanalni proboj, UDP tekmovanje, hkratno odpiranje TCP, toplotno zbiranje in roving zagon plast, namenjena neposredni priključitvi zgornje ravni orodij kot `msync` in `bbb`.
- [mpath-ssh](./mpath-ssh): Na podlagi `hio` natively implementiran asinhroni SSHv2 kontrolni kanal, omogoča prenos `ControlMsg` prek standardnih tokov brez sproščanja zunanje `ssh` procesa.

### Aplikativni terminali, sinhronizacijski pogoni in simulacijski paketi

- [bbb-term](./bbb-term): Terminalski končni avtomat brez runtime odvisnosti (VT razlagalnik, izračun diferenciala mreže Screen, ANSI diferencialno izrisovanje in lokalni spekulacijski odmevni pogon).
- [bbb](./bbb): Medplatformni večpotni interaktivni terminal za šibke omrežje in izvajanje enovrstnih ukazov, združuje `mpath-boot` vso-kanalni proboj, `bbb-term` prediktivni odmev in neopazno samodejno ponovno povezovanje.
- [msync](./msync): Na podlagi FastCDC razdeljevanja, primerjanje področnih povzetkov, zero-RTT diferencialni neposredni potis, `Rc<[ChunkMeta]>` in jedro na jedro SPSC `ComputePool`, prilagodljivi `zstd` neposredni prehod, SSH kontrolni zagon, operacijsko sistemsko naključno fiksno večportno blazino in razdvojenih UDP/TCP koncurrentnosti večpotni visokohitrostni diferencialni sinhronizacijski pogon.
- [mpath-sim](./mpath-sim): Deterministična diskretna dogodkovna omrežna simulacija, ISP token-bucket omejevanje, `ChannelData` ponovna uporaba relaja `RelayLink`, 9-z stanje virtualni NAT in end-to-end vnos napak ter NAT probojski testni paket (`publish = false`).
