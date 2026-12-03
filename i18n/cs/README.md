# Vícestahová vícenosná transportní architektura

`mpath` je samostatná vícestahová transportní protokolová vrstva pro křížuplatnové uzly s vysokou latencí, vysokou ztrátou paketů a omezeným výpočetním výkonem. Využívá jednotný dokončovací/připravenostní asynchronní ovladač a zero-copy buffer pool z `hio`, přičemž navázání řídicí roviny, NAT punching, vícenosné odesílání a přijímání a řízení kongesci podle proudu jsou odděleny do výměnné rodiny krate.

## Okraje modulů a topologie závislostí

```mermaid
flowchart TD
  App["Hornová aplikace nebo virtuální síť"] --> Boot["mpath-boot (dual-stack, 4 kanály pro punching, STUN, simultánní otevření TCP a bootstrap opakového použití)"]
  Msync["msync (vícestahový engine pro inkrementální synchronizaci a příkazová řádka)"] --> Boot
  Bbb["bbb (křížuplatnový vícestahový terminál pro slabé sítě, lokální predikce a transparentní připojení)"] --> Boot
  Bbb --> BbbTerm["bbb-term (čistá stavová mašina, VT parser, synchronizace rozdílů a lokální predikce)"]
  Boot --> Hio["mpath-hio (zero-copy runtime hio, UDP/TCP transportní vrstva a assembly vrstva)"]
  Boot --> Obfs["mpath-obfs (ihash-orientovaná obfuskace toků a demux relace o složitosti O(1))"]
  Boot --> Punch["mpath-punch (dual-stack punching strategie, DualStackProfile a koordinátor)"]
  Boot --> PubIp["mpath-pubip (dual-stack zkoumání veřejné sítě, BT IPv6 DHT a síťové sledování)"]
  Boot --> Ssh["mpath-ssh (nativní hio SSHv2 řídicí kanál)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (vícezměnové DoH resolvování a filtrování proti DNS otravě)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O vícestahová stavová mašina)"]
  Hio --> Ctl["mpath-ctl (bootstrap řídicí roviny a unifikovaný signální kanál)"]
  Hio --> Punch
  Hio --> Link["mpath-link (adresy spojení a AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion a vícespolová statická výčtovka)"]

  Sim["mpath-sim (publish=false diskrétní simulace sítě a multiplexovaný relay)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Koordinace řídicí vrstvy a proces punching

`mpath-ctl` závisí pouze na `mpath-codec` a `thiserror` a není propojen s klasifikací NAT, punching strategií ani datovou rovinou. Rozličné signály procházejí unifikovaným zpravodajským obalem `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` pro oddělení adresních prostor:

- `0x0000..=0x00FF`: inicializace relace a jednání o metadatech více cest
- `0x0100..=0x01FF`: výměna profilu punching schopností a obousměrná koordinace proti kolizi
- `0x0200..=0x02FF`: Cone UDP vícekódová koordinační punching signálace
- `0x0300..=0x03FF`: predikce portů symetrického NAT a sweep punching signálace
- `0x0400..=0x04FF`: koordinace simultánního otevření TCP
- `0x8000..=0xFFFF`: uživatelsky definované rozšíření řízení horní vrstvy

```mermaid
sequenceDiagram
  participant A as Uzel A (mpath-hio / simulace)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Uzel B

  A->>Ctl: Navázání řídicího kanálu (SSH stdio / relay / přímé připojení)
  Ctl-->>B: Navázání obousměrného spolehlivého řídicího kanálu
  Note over A,B: Záložní cesta připravena, relace lze navázat přes RelayLink bez čekací doby

  par Fáze 1: Výměna profilů a určení rolí (0x0100)
    A->>B: PunchProfile (NatType, kandidátská adresa, local_nonce)
    B->>A: PunchProfile (NatType, kandidátská adresa, remote_nonce)
  end
  Note over A,B: Při souběžném zahájení punching oběma stranami se kolizní stvoření bezstavově rozuzlí podle local_nonce > remote_nonce

  alt Splněny podmínky pro přímé připojení
    Note over A,B: Výběr strategie podle 9x9 NAT matrice (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate koordinovaný časový signál
    B-->>A: PunchStrategy::respond odpověď a vázaní lokálního soketu
    A<-->B: Souběžné prozkoumání se stejným handlem a validace PunchPacket
    Note over A,B: Bez přepínání fd, předání Vec<PunchedPath> do vícestahové agregace v mpath-core
  else Blokování symetrickou stěnou nebo časový timeout a backoff cesty
    Note over A,B: Přechod do backoff a ochrany blacklistem, zachování záložní cesty přes RelayLink
  end
```

## Asynchronní a zero-copy návrh

- Převod vlastnictví s dokončovacím ovladačem: `AsyncLink<B: OwnedBuf>` vrací vlastnictví bufferu zpět původní cestou přes `send_to(dst, buf)` a `recv_from(buf)`, v kombinaci s `SlabPage` a `LocalSlabPool` dosáhne nulové alokace z heapu v ustáleném stavu. Na Linuxu se automaticky aktivuje `UDP_SEGMENT` pro dávkové segmenty, na Windows a macOS běží bez problémů.
- Oddělení řídicí a datové roviny: `ControlBootstrap` a `ControlChannel` se starají pouze o první signální navázání a nepropojenou distribuci zpráv, podporují SSH stdio, relay, vlastní transport či přímý bootstrap.
- Symetrický výměnný punching: `PunchStrategy<B, H>` unifikovaně obaluje aktivní `initiate` a pasivní `respond`. Strategie Cone, Sym (včetně EasyTier 84/25 soketového pole a plného cyklu LCG portového rozstřiku) a TCP simultánní otevření jsou začleněny do `mpath-punch`. `DualStackProfile` paralelně soutěží čtyři nezávislé kanály — veřejné IPv4, veřejné IPv6, overlay/LAN IPv4 (Tailscale / LAN) a overlay IPv6. První úspěšné dosáhnutí naváže relaci, zbývající kanály se online teplo agregují přes `HioMpPathAdder`. Cestovní MTU využívá rozlišené prozkoumání: IPv4 `1340->1472 B` a IPv6/overlay `1200->1452 B`, v kombinaci s ochranou `dont_frag_ok`, nulovým RTT zúžením horní hranice přes `EMSGSIZE` a detekcí děr v kombinovaných tocích pro snížení a opakované prozkoumání.
- Asynchronní neblokující vícestahová komunikace a kongescní plánování podle proudu: Každá blokující cesta je asynchronně odčerpávána nezávislým TX úkolem, čímž se eliminuje head-of-line blocking pomalých cest. `StreamClass` přiřazuje `Highspeed` (dekoupling latence od náhodného pádu paketů, adaptivní odemknutí trTCM pro znovu-prozkoumání) pro vysokou propustnost a streamingové toky a `Smooth` pro pozadové synchronizační toky, v kombinaci s ECF/BLEST heterogenním RTT plánováním, které zabrání křížovému provozu veřejné sítě a nízkolatencních tunelů a přezpočetí. TCP podcesta s deklarovaným `RELIABLE_STREAM` přeskočí paketové přenosy a sekundární kongescní řízení.

## Volba a vestavěný rámec pro simulaci sítě

Srovnání běžných řešení pro simulaci sítě v Rustu:

| Řešení                   | Funkční mechanismus                                                                 | Příslušná vrstva                                 | Shoda s `hio` a transportní stavovou mašinou                                                                                         |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministické virtuální hodiny a kompozitní fronty                                | UDP / QUIC protokolová vrstva                    | Nejblíži koncepčně, ale není nativně kompatibilní s `AsyncLink<OwnedBuf>` a vícestahovou NAT maticí                                  |
| `turmoil`                | Zakládá `tokio::net` pro vložení latence a pádu paketů                              | Tokio distribuované služby                       | Těsně vázané na `tokio`, nepoužitelné pro sans-I/O a `hio`                                                                           |
| `madsim`                 | Nahrazuje Tokio runtime a přebírá hodiny i zdroj náhodnosti                         | Deterministické testy Tokio clusterů             | Silně vázané na `tokio`, zavádí intenzivní vazbu na runtime                                                                          |
| `Linkem`                 | Linux `netns` a kernel `netem` virtuální síťové karty                               | Black-box testování skutečných binárek na Linuxu | Vyžaduje root práva na Linuxu, nelze lokálně na macOS reprodukovat v milisekundách                                                   |
| [mpath-sim](./mpath-sim) | Deterministické diskrétní-událostní hodiny, `LinkProfile` a 9-stavové virtuální NAT | Jadro protokolu, punching stroj a ovládání `hio` | Nulové externí runtime závislosti, podpora milisekundové replikace WAN pádu paketů, ISP token-bucket limitace a NAT punching do 10 s |

Simulační balíček má v `Cargo.toml` nastavené `publish = false`. Problémy se nejdříve replikují a řeší offline v [mpath-sim](./mpath-sim), poté se provede multiuzel test na veřejné síti.

## Přehled modulů

Workspace obsahuje 17 high-cohesion balíčků s plně aktivovaným nulovým používáním `Arc` / `Mutex` / atomických proměnných a plným `ihash` statickým gate:

### Základní rozhraní a protokolová vrstva

- [mpath-codec](./mpath-codec): Binární kodek, definuje `Reader`, `Writer`, `Encode` a `Decode`.
- [mpath-link](./mpath-link): Model adres spojení a schopnostních bitů bez vazby na runtime, definuje zero-copy asynchronní `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Dekouplingovaná abstrakce navázání řídicí roviny a signálního kanálu, definuje `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` a segmentovanou `ControlMsg`.
- [mpath-doh](./mpath-doh): Vícezměnový RFC 8484 DoH resolvér založený na `hio`, s vestavěným whitelistem bootstrap IP (domácí i zahraniční), hedging závodem a filtrem proti DNS otravě.
- [mpath-nat](./mpath-nat): 9-stavový model `NatType`, kodek RFC 5389 STUN, `NatClassifier` a bezstavový kodek NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): Dual-stack zkoumání veřejného IPv4 / IPv6, extrakce adres overlay sítě (Tailscale/WireGuard) podle dráhy, BT IPv6 Mainline DHT (BEP 32 / BEP 42) a cold start z univerzitních zrcadel, křížuplatnové naslouchání na události dispojení a cross-core SPSC cache.
- [mpath-obfs](./mpath-obfs): Podpora ultra-rychlé `ihash` obfukační hlavičky (20 B) a single-pass hardwarového `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 B), v kombinaci s `O(1)` demux relace a 2048bitovým skluzavkovým oknem proti přehrávání.

### Kongescní řízení, jádro, punching a runtime vrstva

- [mpath-cc](./mpath-cc): Vícespolový staticky výčtový kongescní engine (`Congestion` propaguje sdílený `CoreState`, pokrývá strategie `Highspeed`, `Smooth`, `Balanced`, `Fixed` a horké přepínání).
- [mpath-core](./mpath-core): Čistá sans-I/O vícestahová ARQ stavová mašina, poskytuje nezávislý prostor paketových sekvencí, `FlightRing` pevné délky pro sledování v letu, skluzavkovou bitmapu `RecvBitmap`, cross-path 64-bit `SNACK`, democi `ACK_FREQUENCY`, výslužbu `SkipSeq`, bypass `RELIABLE_STREAM`, mikro-redundantní klonování záverečných paketů a zero-copy příjem přes `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): Dual-stack paralelní koordinace punching a vícespolová implementace, s vestavěným `DualStackProfile`, `PunchCoordinator` a strategiemi Cone UDP (`0x0200`), symetrický NAT predikční sweep (`0x0300`) a TCP simultánní otevření (`0x0400`).
- [mpath-hio](./mpath-hio): Single-core zero-copy asynchronní runtime a transportní vrstva založená na `hio`, poskytuje `SlabPage`, `LocalSlabPool`, dávkový příjem a odesílání s offloadem `UDP_SEGMENT` / `ECN_ECT0`, 4úrovňovou bitmapu `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` pro dynamické horké přidání cesty, reklamací slotů mrtvých cest a `MpShardHandle`.
- [mpath-boot](./mpath-boot): Opětně použitelná dual-stack 4-kanálová punching vrstva s UDP závodem, TCP simultánním otevřením, horkou agregací a roaming bootstrapem, přímé napojení pro horní nástroje jako `msync` a `bbb`.
- [mpath-ssh](./mpath-ssh): Asynchronní řídicí kanál SSHv2 nativně implementovaný na `hio`, umožňuje přenos `ControlMsg` přes standardní datastreamy bez spuštění externího `ssh` procesu.

### Aplikace terminálů, synchronizační engine a simulační balíčky

- [bbb-term](./bbb-term): Terminálová stavová mašina bez runtime závislostí (VT parser, výpočet rozdílů mřížky Screen, inkrementální ANSI vykreslování a lokální spekulativní echo engine).
- [bbb](./bbb): Křížuplatnový vícestahový interaktivní terminál pro slabé sítě a nástroj pro provádění jednoduchých příkazů, kombinuje full-channel punching z `mpath-boot`, prediktivní echo z `bbb-term` a bezchybné automatické připojení.
- [msync](./msync): Vícestahový vysoce rychlý inkrementální synchronizační engine založený na FastCDC rozkusu, srovnávání digestů rozsahů, zero-RTT inkrementálním přímém pushu, `Rc<[ChunkMeta]>` a per-core SPSC `ComputePool`, adaptivním `zstd` passthrough, SSH řídicím bootstrap, OS-náhodném fixním víceportovém poolu a dekkoplovaném UDP/TCP paralelním provozu.
- [mpath-sim](./mpath-sim): Deterministická diskrétní-událostní simulace sítě, ISP token-bucket limitace, `ChannelData` multiplex relay `RelayLink`, 9-stavové virtuální NAT a end-to-end fault injection a NAT punching test balíček (`publish = false`).
