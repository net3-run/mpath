# Architettura di trasmissione multipath multi-carrier

`mpath` è un protocollo di trasmissione multipath indipendente, progettato per nodi cross-platform ad alta latenza, alto tasso di perdita e risorse di calcolo limitate. Adotta `hio` come driver asincrono unificato completion-based/ready-based e un pool di buffer zero-copy, sciogliendo il collegamento del piano di controllo, il punching NAT, la trasmissione multi-carrier e il controllo di congestione per flusso in una famiglia di crate plug-in.

## Confini dei moduli e topologia delle dipendenze

```mermaid
flowchart TD
  App["Applicazione superiore o rete virtuale"] --> Boot["mpath-boot (punching dual-stack a 4 canali, STUN, TCP simultaneous open e bootstrap di riuso)"]
  Msync["msync (motore di sincronizzazione incrementale multipath e riga di comando)"] --> Boot
  Bbb["bbb (terminale multipath cross-platform per reti deboli, previsione locale e riconnessione trasparente)"] --> Boot
  Bbb --> BbbTerm["bbb-term (parsing VT a pura macchina a stati, sincronizzazione differenziale e previsione locale)"]
  Boot --> Hio["mpath-hio (runtime zero-copy hio, carrier UDP/TCP e layer di assemblaggio)"]
  Boot --> Obfs["mpath-obfs (obfuscation dei flussi basata su ihash e de-multiplexing di sessione O(1))"]
  Boot --> Punch["mpath-punch (strategie di punching dual-stack, DualStackProfile e coordinatore)"]
  Boot --> PubIp["mpath-pubip (rilevamento IPv4/IPv6 pubblico dual-stack, DHT BT IPv6 e ascolto di rete)"]
  Boot --> Ssh["mpath-ssh (canale di controllo SSHv2 nativo hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (risoluzione DoH multi-source e filtro anti-avvelenamento)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (macchina a stati multipath sans-I/O)"]
  Hio --> Ctl["mpath-ctl (bootstrap di controllo e signaling unificato)"]
  Hio --> Punch
  Hio --> Link["mpath-link (indirizzi di link e AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion ed enumerazione statica multi-strategia)"]

  Sim["mpath-sim (simulazione di rete a eventi discreti con publish=false e relay di riuso)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Coordinamento del layer di controllo e flusso di punching

`mpath-ctl` dipende solo da `mpath-codec` e `thiserror`, senza accoppiamento con classificazione NAT, strategie di punching o piano dati. Le varie segnalazioni vengono isolate nello spazio di routing tramite un envelope di messaggi unificato `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: Inizializzazione sessione e negoziazione metadati multipath
- `0x0100..=0x01FF`: Scambio di profili di capacità punching e coordinamento anti-collisione a doppio lato
- `0x0200..=0x02FF`: Signaling per punching UDP Cone multi-porta coordinato
- `0x0300..=0x03FF`: Signaling per previsione porta NAT simmetrico e scanning punching
- `0x0400..=0x04FF`: Signaling per coordinamento TCP simultaneous open
- `0x8000..=0xFFFF`: Estensioni di controllo personalizzate per business a livello superiore

```mermaid
sequenceDiagram
  participant A as Nodo A (mpath-hio / simulazione)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nodo B

  A->>Ctl: Collegamento canale di controllo (SSH stdio / relay / diretta)
  Ctl-->>B: Stabilire canale di controllo bidirezionale affidabile
  Note over A,B: Percorso di fallback pronto, sessione avviabile tramite RelayLink senza attese

  par Fase 1: Scambio di profili e arbitrato di ruolo (0x0100)
    A->>B: PunchProfile (NatType, indirizzi candidati, local_nonce)
    B->>A: PunchProfile (NatType, indirizzi candidati, remote_nonce)
  end
  Note over A,B: In caso di punching simultaneo di entrambe le parti, lo stallo anti-collisione si risolve in modo stateless con local_nonce > remote_nonce

  alt Condizioni di collegamento diretto soddisfatte
    Note over A,B: Selezione strategia secondo matrice NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate signaling coordinato e temporizzato
    B-->>A: PunchStrategy::respond risposta e binding socket locale
    A<-->B: Probe concorrenti sullo stesso handle e validazione PunchPacket
    Note over A,B: Consegna di Vec<PunchedPath> a mpath-core per aggregazione multipath senza switching di fd
  else Blocco da wall simmetrico o backoff per timeout del percorso
    Note over A,B: Attivazione backoff e protezione blacklist, mantenimento di RelayLink come percorso di fallback
  end
```

## Design asincrono e zero-copy

- Passaggio di proprietà completion-based: `AsyncLink<B: OwnedBuf>` restituisce la proprietà del buffer lungo il percorso originale tramite `send_to(dst, buf)` e `recv_from(buf)`, abbinato a `SlabPage` e `LocalSlabPool` per raggiungere allocazione zero-heap in regime stazionario. Su Linux viene abilitato automaticamente il batch `UDP_SEGMENT`; su Windows e macOS funziona senza interruzioni.
- Piano di controllo e piano dati disaccoppiati: `ControlBootstrap` e `ControlChannel` si occupano solo del collegamento iniziale di signaling e della distribuzione di messaggi senza accoppiamento, adattandosi a SSH stdio, relay, trasporto personalizzato o bootstrap diretto.
- Punching simmetrico plug-in: `PunchStrategy<B, H>` incapsula in modo unificato `initiate` (lato attivo) e `respond` (lato passivo); le strategie Cone, Sym (incluso array socket 84/25 EasyTier e iniezione porte LCG a ciclo completo) e TCP simultaneous open sono tutte integrate in `mpath-punch`; `DualStackProfile` compete simultaneamente su quattro canali indipendenti: IPv4 pubblico, IPv6 pubblico, IPv4 overlay/LAN (Tailscale / LAN) e IPv6 overlay. Il primo canale raggiunto stabilisce la sessione; gli altri vengono aggregati in hot online tramite `HioMpPathAdder`. La MTU del percorso adotta la distinzione di famiglie: probing su `1340->1472 B` per IPv4 e `1200->1452 B` per IPv6/overlay, combinata con protezione `dont_frag_ok`, riduzione del limite superiore con zero RTT su `EMSGSIZE` e downgrade on-demand con re-probing in caso di rilevamento di black hole su flussi misti.
- Multipath asincrono non bloccante e schedulazione di congestione per flusso: ogni percorso bloccante viene svuotato asincronamente da un task TX indipendente, eliminando il head-of-line blocking dei percorsi lenti; `StreamClass` assegna `Highspeed` (gradiente di latenza disaccoppiato dalla perdita casuale, sblocco adattivo di probing per trTCM rate-limiting) ai flussi ad alto throughput e on-demand, e `Smooth` ai flussi di sincronizzazione in background, abbinati a ECF/BLEST per lo scheduling RTT eterogeneo al fine di evitare il reordinamento bloccante da mescolamento di reti pubbliche e tunnel a bassa latenza; i sotto-percorsi TCP con `RELIABLE_STREAM` dichiarata saltano la retransmissione a livello di pacchetto e il controllo di congestione secondario.

## Scelta della simulazione di rete e framework integrato

Confronto tra le soluzioni di simulazione di rete comuni in Rust:

| Soluzione                | Meccanismo di runtime                                                             | Livello applicabile                                | Adeguatezza con `hio` e macchine a stati di trasmissione                                                                                                       |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Orologio virtuale deterministico e code componibili                               | Stack protocollo UDP / QUIC                        | L'approccio è il più vicino, ma non adatta nativamente `AsyncLink<OwnedBuf>` e la matrice NAT multipath                                                        |
| `turmoil`                | Intercezione di `tokio::net` per iniettare latenza e perdita                      | Servizi distribuiti Tokio                          | Vincolato a `tokio`, non applicabile a sans-I/O e `hio`                                                                                                        |
| `madsim`                 | Sostituzione del runtime Tokio con hijack di clock e source di random             | Test deterministici di cluster Tokio               | Forte accoppiamento a `tokio`, introduce un pesante runtime coupling                                                                                           |
| `Linkem`                 | `netns` Linux e `netem` kernel con NIC virtuale                                   | Stress test black-box binari reali Linux           | Richiede privilegi root Linux, non può replicare a livello di millisecondi su macOS in locale                                                                  |
| [mpath-sim](./mpath-sim) | Orologio a eventi discreti deterministico, `LinkProfile` e NAT virtuale a 9 stati | Nucleo protocollo, punching machine e driver `hio` | Zero dipendenze esterne di runtime, supporta replicazione a livello di millisecondi entro 10 s di perdita WAN, rate-limiting a bucket token ISP e punching NAT |

Il pacchetto di simulazione imposta `publish = false` in `Cargo.toml`; i problemi vengono replicati e corretti offline in [mpath-sim](./mpath-sim) per poi procedere con test pubblici multi-macchina.

## Elenco dei moduli

Il workspace comprende 17 pacchi altamente coesi con zero `Arc` / `Mutex` / variabili atomiche e gate statici `ihash` su tutta la superficie:

### Interfacce base e layer di protocollo

- [mpath-codec](./mpath-codec): codificatore e decodificatore binario, definisce `Reader`, `Writer`, `Encode` e `Decode`.
- [mpath-link](./mpath-link): modello di indirizzi di link e bit di capacità senza accoppiamento di runtime, definisce `AsyncLink<B: OwnedBuf>` asincrono zero-copy.
- [mpath-ctl](./mpath-ctl): astrazione disaccoppiata del collegamento del piano di controllo e del canale di signaling, definisce `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` e `ControlMsg` per dominio.
- [mpath-doh](./mpath-doh): risolutore DoH multi-source RFC 8484 basato su `hio`, con whitelist di IP bootstrap nazionali e internazionali integrata, hedging racing e filtro anti-avvelenamento.
- [mpath-nat](./mpath-nat): modello `NatType` a 9 stati, codifica/decodifica STUN RFC 5389, `NatClassifier` e codifica/decodifica stateless per NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): rilevamento IPv4 / IPv6 pubblico dual-stack, estrazione per canale di indirizzi overlay (Tailscale/WireGuard), cold start del DHT Mainline BT IPv6 (BEP 32 / BEP 42) con mirror universitari, ascolto di eventi di disconnessione cross-platform e cache SPSC cross-core.
- [mpath-obfs](./mpath-obfs): supporto per header di obfuscation `ihash` ultra-rapido (20 byte) e AEAD hardware single-pass `AES-128/256-GCM` / `AEGIS-128L` (32 byte), combinati con de-multiplexing di sessione `O(1)` e finestra scorrevole anti-replay da `2048` bit.

### Controllo di congestione, kernel, punching e layer di runtime

- [mpath-cc](./mpath-cc): motore di controllo di congestione a enumerazione statica multi-strategia (`Congestion` promuove `CoreState` condiviso, copre le strategie `Highspeed`, `Smooth`, `Balanced`, `Fixed` e hot-swap).
- [mpath-core](./mpath-core): pura macchina a stati ARQ multipath sans-I/O, fornisce spazio di numerazione pacchetti indipendente, `FlightRing` a lunghezza fissa per tracking in-flight, bitmap scorrevole `RecvBitmap`, `SNACK` 64-bit cross-path, riduzione `ACK_FREQUENCY`, retirement `SkipSeq`, bypass `RELIABLE_STREAM`, clonazione micro-redundante dei pacchetti di coda e percorso di ricezione zero-copy `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): coordinamento di punching concurrente dual-stack e implementazione multi-strategia, integra `DualStackProfile`, `PunchCoordinator` e le strategie Cone UDP (`0x0200`), previsione e scanning NAT simmetrico (`0x0300`), TCP simultaneous open (`0x0400`).
- [mpath-hio](./mpath-hio): runtime asincrono zero-copy single-core e carrier di trasmissione basato su `hio`, fornisce `SlabPage`, `LocalSlabPool`, invio/ricezione in batch e offload `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` a 4 livelli con bitmap, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, hot-add dinamico di percorsi tramite `HioMpPathAdder`, recupero slot di percorsi inattivi e `MpShardHandle`.
- [mpath-boot](./mpath-boot): layer riutilizzabile di punching dual-stack a 4 canali, UDP racing, TCP simultaneous open, hot aggregation e bootstrap di roaming, per l'accesso diretto di strumenti superiori come `msync` e `bbb`.
- [mpath-ssh](./mpath-ssh): canale asincrono di controllo SSHv2 implementato nativamente su `hio`, consente di trasferire `ControlMsg` tramite stream standard senza generare un processo `ssh` esterno.

### Terminali applicativi, motore di sincronizzazione e pacchetto di simulazione

- [bbb-term](./bbb-term): macchina a stati del terminale senza dipendenze di runtime (parser VT, calcolatore di differenze della griglia Screen, rendering ANSI incrementale e motore di echo speculativo locale).
- [bbb](./bbb): terminale interattivo multipath cross-platform per reti deboli e strumento di esecuzione comandi a riga singola, combina punching su tutti i canali di `mpath-boot`, echo predittivo di `bbb-term` e riconnessione automatica trasparente.
- [msync](./msync): motore di sincronizzazione incrementale ad alta velocità multipath basato su chunking FastCDC, confronto di range digram, push incrementale zero RTT, `Rc<[ChunkMeta]>` e `ComputePool` SPSC per-core, trasparenza adattiva `zstd`, bootstrap di controllo SSH, pool multi-porta randomizzato e fisso a livello di OS e concurrency UDP/TCP disaccoppiata.
- [mpath-sim](./mpath-sim): pacchetto di test per simulazione di rete a eventi discreti deterministica, rate-limiting a bucket token ISP, relay di riuso `RelayLink` su `ChannelData`, NAT virtuale a 9 stati e iniezione di guasti end-to-end e test di punching NAT (`publish = false`).
