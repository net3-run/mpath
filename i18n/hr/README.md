# Arhitektura višestrukih putova i više nosača za prijenos

`mpath` je samostalan višeputni transportni protokolni stek namijenjen visokim latencijama, velikom gubitku paketa i ograničenim računalnim resursima na krozplatformskim čvorovima; usvaja `hio` jedinstveni asinkroni pokretač modela završetka/spremnosti s zero-copy bazenom bafera, te odvajanje uspostave kontrolne ravnice, NAT probijanja, slanja/primanja s više nosača i upravljanja gušenjem po struji u upojtive obitelji crate-ova.

## Granice modula i topologija ovisnosti

```mermaid
flowchart TD
  App["Gornji sloj aplikacija ili virtualna mreža"] --> Boot["mpath-boot (dvostruki stek, 4-kanalno probijanje, STUN, TCP istovremeno otvaranje i reuse bootstrapping)"]
  Msync["msync (višeputni inkrementalni motor za sinkronizaciju i komandna linija)"] --> Boot
  Bbb["bbb (krozplatformski višeputni terminal za slabu mrežu, lokalna predikcija i neprimjetno ponovno povezivanje)"] --> Boot
  Bbb --> BbbTerm["bbb-term (čista stanjna mašina za VT parsing, diferencijalna sinkronizacija i lokalna predikcija)"]
  Boot --> Hio["mpath-hio (hio zero-copy runtime, UDP/TCP nosači i sloj sastavljanja)"]
  Boot --> Obfs["mpath-obfs (obfuskacija struje zasnovana na ihashu i O(1) demultiplexiranje sesija)"]
  Boot --> Punch["mpath-punch (dvostruki stek strategije probijanja, DualStackProfile i koordinator)"]
  Boot --> PubIp["mpath-pubip (dvostruki stek detekcija javnih IP adresa, BT IPv6 DHT i mrežno nadziranje)"]
  Boot --> Ssh["mpath-ssh (nativni hio SSHv2 kontrolni kanal)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (višesložno DoH rješavanje i filtriranje protoksidbe)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O višeputna stanjna mašina)"]
  Hio --> Ctl["mpath-ctl (kontrolno bootstrapping i jedinstvena signalizacija)"]
  Hio --> Punch
  Hio --> Link["mpath-link (kanalske adrese i AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion i višestrategijski statički enum)"]

  Sim["mpath-sim (publish=false deterministička diskretna mrežna simulacija i reuse relay)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Koordinacija kontrolnog sloja i proces probijanja

`mpath-ctl` ovisi isključivo o `mpath-codec` i `thiserror`, bez sprega s NAT klasifikacijom, strategijama probijanja ni podatkovnom ravnicom. Različite signalizacije izoliraju routing prostor kroz jedinstveni omot poruke `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: Inicijalizacija sesije i pregovor višeputnih metapodataka
- `0x0100..=0x01FF`: Razmjena profila sposobnosti probijanja i dvosmjerna koordinacija protiv kolizije
- `0x0200..=0x02FF`: Cone UDP višeporotska koordinirana signalizacija probijanja
- `0x0300..=0x03FF`: Prediktivno skeniranje frekvencija simetričnog NAT porta i signalizacija probijanja
- `0x0400..=0x04FF`: Koordinirana signalizacija TCP istovremenog otvaranja
- `0x8000..=0xFFFF`: Prilagođena kontrolna ekstenzija gornjeg sloja

```mermaid
sequenceDiagram
  participant A as Čvor A (mpath-hio / simulacija)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Čvor B

  A->>Ctl: Uspostava kontrolnog kanala (SSH stdio / relay / izravno)
  Ctl-->>B: Izgradnja dvosmjernog pouzdanog kontrolnog kanala
  Note over A,B: Osnovni put spreman, sesija se može uspostaviti putem RelayLink bez čekanja

  par Faza 1: Razmjena profila i odluka o ulozi (0x0100)
    A->>B: PunchProfile (NatType, adrese kandidata, local_nonce)
    B->>A: PunchProfile (NatType, adrese kandidata, remote_nonce)
  end
  Note over A,B: Ako obje strane istovremeno pokrenu probijanje, bezstanjno razrješenje kolizije po local_nonce > remote_nonce

  alt Ako su uvjeti izravnog povezivanja zadovoljeni
    Note over A,B: Strategija se odabire po 9x9 NAT matriksu (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate koordinirana vremenska signalizacija
    B-->>A: PunchStrategy::respond odgovor i vezanje lokalnog soketa
    A<-->B: Konkurentno istraživanje istog handlea i provjera PunchPacket
    Note over A,B: Zero-fd prijenos Vec<PunchedPath> u mpath-core višeputnu agregaciju
  else Blokada simetričnog zida ili timeout povlačenja puta
    Note over A,B: Ulazak u backoff i crnu listu zaštite, zadržavanje RelayLink rezervni put
  end
```

## Asinkrono i zero-copy dizajn

- Prijenos vlasništva u modelu završetka: `AsyncLink<B: OwnedBuf>` vraća vlasništvo bafera putem `send_to(dst, buf)` i `recv_from(buf)`, u kombinaciji s `SlabPage` i `LocalSlabPool` ostvaruje stabilno stanje bez dodijeljenja hrpete; na Linuxu automatski omogućuje grupnu `UDP_SEGMENT` obradu, a na Windowsu i macOS-u pokreće se bešavno.
- Odvajanje kontrolne i podatkovne ravnice: `ControlBootstrap` i `ControlChannel` odgovorni su isključivo za početnu signalizaciju uspostave i odvojenu distribuciju poruka, prilagođeni SSH stdio, relay-u, prilagođenom transportu ili izravnom bootstrappingu.
- Simetrično upojtvo probijanje: `PunchStrategy<B, H>` jedinstveno inkapsulira aktivnu stranu `initiate` i pasivnu stranu `respond`; Cone, Sym (uključujući EasyTier 84/25 soket matricu i punog ciklusa LCG prskanje portova) te TCP istovremeno otvaranje strategije ugrađene su u `mpath-punch`; `DualStackProfile` istovremeno konkurentno natječe javni IPv4, javni IPv6, overlay/LAN IPv4 (Tailscale / LAN) i overlay IPv6 kroz četiri neovisna kanala, prvo pogađanje uspostavlja sesiju, a ostali kanali se online vruće agregiraju putem `HioMpPathAdder`; put MTU detektira se po IPv4 `1340->1472 B` i IPv6/overlay `1200->1452 B` obitelji s kombinacijom `dont_frag_ok` zaštite, `EMSGSIZE` zero-RTT suženjem gornje granice i detekcijom crne rupe miješanog streama za po potrebi stepenovanje i ponovno istraživanje.
- Asinkrono neblokiranu višeputnu i po-strujno gušenje raspoređivanje: Svaki blokiran put ima nezavisni TX zadatak za asinkrono praznjenje, eliminirajući head-of-line blokadu na spori put; `StreamClass` dodjeljuje `Highspeed` (odvojena latencija gradijenta i nasumični gubitak paketa, trTCM ograničenje adaptivnim otključavanjem za ponovno istraživanje) za visok propusni i VoD streamove, `Smooth` za pozadinski sinkroni streamove, te uz ECF/BLEST heterogeno RTT raspoređivanje izbjegava miješano pokretanje javne i niske latencije tunela koje bi izazvalo reorder blokadu; TCP podputovi koji deklariraju `RELIABLE_STREAM` preskašu ponovno slanje na razini paketa i sekundarno upravljanje gušenjem.

## Odabir mrežne simulacije i ugrađeni okvir

Usporedba često korištenih Rust mrežnih simulacijskih opcija:

| Opcija                   | Mehanizam rada                                                               | Primjenjivi sloj                                    | Sukladnost s `hio` i transportnom stanskom mašinom                                                                                               |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministički virtualni sat i kombinabilni redovi                          | UDP / QUIC protokolni stek                          | Najbliži pristup, ali nije nativno prilagođen `AsyncLink<OwnedBuf>` i višeputnom NAT matriksu                                                    |
| `turmoil`                | Presretanje `tokio::net` za ubacivanje latencije i gubitka                   | Tokio distribuirane usluge                          | Vezan uz `tokio`, nije primjenjiv za sans-I/O i `hio`                                                                                            |
| `madsim`                 | Zamjena Tokio runtime-a i preusmjeravanje sata i nasumičnog izvora           | Tokio cluster deterministički test                  | Jačka vezanost uz `tokio`, uvodi tešku runtime spregu                                                                                            |
| `Linkem`                 | Linux `netns` i kernel `netem` virtualni mrežni sučelja                      | Linux stvarni binarni crni kutni opterećenje        | Ovisan o Linux root pristupu, nije moguće lokalno reproducirati na macOS u milisekundama                                                         |
| [mpath-sim](./mpath-sim) | Deterministički diskretni događaji, `LinkProfile` i 9-zastavno virtualni NAT | Protokolno jezgro, punching mašina i `hio` pokretač | Nula vanjskih runtime ovisnosti, podržava milisekundnu reprodukciju WAN gubitka paketa, ISP token bucket ograničenja i NAT probijanja unutar 10s |

Simulacijski paket u `Cargo.toml` ima postavljen `publish = false`; problemi se prvo offline reproduciraju i rješavaju u [mpath-sim](./mpath-sim), a zatim se izvodi višestručni javni test.

## Popis modula

Radni prostor sadrži 17 paketa visoke kohezije, s punim uključivanjem nula `Arc` / `Mutex` / atomskih varijabli i punim `ihash` statičkim provjerama:

### Osnovna sučelja i protokolni sloj

- [mpath-codec](./mpath-codec): Binarni kodir-dekodir, definira `Reader`, `Writer`, `Encode` i `Decode`.
- [mpath-link](./mpath-link): Model kanalskih adresa i bitova sposobnosti bez runtime sprega, definira zero-copy asinkrono `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Odvojena kontrolna ravnica uspostave i apstrakcija signalizacijskog kanala, definira `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` i domenski `ControlMsg`.
- [mpath-doh](./mpath-doh): Višesložni RFC 8484 DoH rješivač zasnovan na `hio`, s ugrađenom bijelom listom boot IP adresa (domaća i inozemna), hedge racing i filtriranje protoksidbe.
- [mpath-nat](./mpath-nat): 9-zastavno `NatType` model, RFC 5389 STUN kodiranje/dekodiranje, `NatClassifier` i NAT-PMP (RFC 6886) / PCP (RFC 6887) bezstanjno kodiranje/dekodiranje.
- [mpath-pubip](./mpath-pubip): Dvostruki stek detekcija javnih IPv4 / IPv6, ekstrakcija overlay (Tailscale/WireGuard) adresa po prugama, BT IPv6 Mainline DHT (BEP 32 / BEP 42) i univerzitetni mirror hladno pokretanje, krozplatformski nadziranje prekida i prekerni SPSC keš.
- [mpath-obfs](./mpath-obfs): Podrška za ultra-brzu `ihash` obfuskacijsku zaglavlje (20 bajtova) i jednoprolažni hardverski `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bajta), u kombinaciji s `O(1)` demultiplexiranjem sesija i `2048` bit kliznim prozorom zaštite od replay-ja.

### Upravljanje gušenjem, jezgro, probijanje i runtime sloj

- [mpath-cc](./mpath-cc): Višestrategijski statički enum motor upravljanja gušenjem (`Congestion` promovira dijeljeni `CoreState`, obuhvaćajući `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategije i vruće prebacivanje).
- [mpath-core](./mpath-core): Čista sans-I/O višeputna ARQ stanjna mašina, pruža neovisni prostor brojeva paketa, fiksne duljine `FlightRing` prsten za praćenje u tranzitu, klizni bitmap `RecvBitmap`, prekrižni 64-bit `SNACK`, `ACK_FREQUENCY` smanjenje učestalosti, `SkipSeq` otpuštanje, `RELIABLE_STREAM` bypass, mikroredundantno kloniranje završnog paketa i `on_datagram_bytes` zero-copy put primanja.
- [mpath-punch](./mpath-punch): Dvostruki stek konkurentno probijanje koordinatora i višestrategijska implementacija, ugrađeni `DualStackProfile`, `PunchCoordinator` te Cone UDP (`0x0200`), simetrični NAT prediktivni frekvencijski sken (`0x0300`) i TCP istovremeno otvaranje (`0x0400`) strategije.
- [mpath-hio](./mpath-hio): Jednojezgreni zero-copy asinkroni runtime i transportni nosači zasnovani na `hio`, pružaju `SlabPage`, `LocalSlabPool`, grupno slanje/primanje i `UDP_SEGMENT` / `ECN_ECT0` offloading, 4-rang klizni bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dinamičko vruće dodavanje puta te oslobađanje slotova mrtvih putova i `MpShardHandle`.
- [mpath-boot](./mpath-boot): Ponovno upotrebljiv dvostruki stek 4-kanalno probijanje, UDP racing, TCP istovremeno otvaranje, vruća konvergencija i roaming bootstrapping sloj, direktno povezan s gornjim alatima poput `msync` i `bbb`.
- [mpath-ssh](./mpath-ssh): Asinkroni SSHv2 kontrolni kanal nativno implementiran na `hio`, bez potrebe za deriviranjem vanjskog `ssh` procesa, prenosi `ControlMsg` putem standardnih streamova.

### Aplikacijski terminali, sinkroni motori i simulacijski paketi

- [bbb-term](./bbb-term): Terminalna stanjna mašina bez runtime ovisnosti (VT parser, Screen mrežna razlika računanje, ANSI inkrementalni render i lokalni spekulativni eko motor).
- [bbb](./bbb): Krozplatformski višeputni interaktivni terminal za slabu mrežu i jednoredni alat za izvođenje komandi, kombinacija `mpath-boot` sve-kanalnog probijanja, `bbb-term` prediktivnog eka i bešavnog automatskog ponovnog povezivanja.
- [msync](./msync): Višeputni visok brzinski inkrementalni motor za sinkronizaciju zasnovan na FastCDC chunkiranju, upoređivanju sažetka raspona, zero-RTT inkrementalnom direktan pushu, `Rc<[ChunkMeta]>` i po-jedru SPSC `ComputePool`, adaptivni `zstd` passthrough, SSH kontrolni bootstrap, nasumično fiksni višeporotski pool i odvojeni UDP/TCP konkurentni.
- [mpath-sim](./mpath-sim): Deterministički diskretni događaji mrežna simulacija, ISP token bucket ograničenje, `ChannelData` reuse relay `RelayLink`, 9-zastavno virtualni NAT i kraj do kraja injekcija kvarova i NAT probijanje testni paket (`publish = false`).
