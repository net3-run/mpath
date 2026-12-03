# Perforazione NAT dual-stack e bootstrap multi-path

`mpath-boot` estrae il flusso di instaurazione delle connessioni delle applicazioni multi-path in un livello di bootstrap indipendente: riflessione STUN, perforazione NAT concorrente su quattro canali tra rete pubblica e rete overlay/interna, gara UDP, apertura simultanea TCP e roaming con cambio di porta in caso di perdita della rete, condiviso da [msync](https://atomgit.com/net3/mpath/tree/main/msync) e [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

A livello sottostante utilizza [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) e [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Il client esegue il fallback concorrente secondo la RFC 8305: 200 ms dopo l'avvio della perforazione NAT UDP, avvia contemporaneamente la connessione verso tutti i candidati TCP; vince il primo che riesce e, quando UDP è bloccato, non attende più l'intera finestra di perforazione. Il profilo dei candidati scansiona prima le interfacce locali e, in assenza di IPv6 pubblico o ULA, salta lo STUN v6.

## Utilizzo e interfacce

```rust
//! Dimostra la costruzione della vista delle porte condivise, del profilo dei candidati dual-stack e dei carrier in chiaro/offuscati.

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // Aggrega le porte UDP condivise delle quattro corsie e le porte TCP in ascolto
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Costruisce il profilo dei candidati per la perforazione NAT in base all'IP visibile al peer ed estrae l'elenco degli indirizzi UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Carrier in chiaro o offuscati a configurazione zero, selezionabili per la successiva instaurazione della connessione
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Carrier di trasporto

- `PlainCarrier`: utilizza direttamente il trasporto UDP/TCP in chiaro di `HioLink`.
- `ObfsCarrier`: avvolge ogni sotto-percorso UDP/TCP con `ObfsLink`, adatto al demultiplexing delle porte condivise.
- `AeadCarrier`: carrier AES-256-GCM direzionale; due schedulazioni di chiavi vengono espanse una sola volta e condivise tramite `Rc` con tutti i socket di perforazione.

### Pool di porte e profilo dei candidati

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: esegue il binding dei canali concorrenti v4/v6 per la rete pubblica e la rete overlay e completa la riflessione STUN.
- `SharedBootPool`: memorizza nella cache le mappature STUN del daemon, la vista delle interfacce di rete locali e le porte in ascolto; `fetch_refresh` / `apply_refresh` supportano l'aggiornamento incrementale in background senza lock.
- Mappatura delle porte del gateway: all'avvio rileva il gateway predefinito, richiede lease UDP/TCP secondo RFC 6886 NAT-PMP / RFC 6887 PCP, rinnova i lease in background in base alla loro durata e li rilascia alla distruzione. Ogni richiesta ha un timeout breve; in assenza di gateway o in ambienti CI, il bootstrap non viene bloccato.

### Instaurazione della connessione, riutilizzo e roaming

- `boot_client_p2p` / `boot_server_p2p`: instaurazione di connessioni punto-punto dual-stack per singola sessione e hot aggregation della perforazione NAT in background.
- `boot_mux_client` / `mux_daemon_spray`: instaurazione di connessioni offuscate multi-sessione sulla porta condivisa del daemon, spray coordinato per NAT simmetrico e apertura simultanea TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: dopo un cambio di rete, esegue il probing con una nuova porta UDP e migra le sessioni multi-path esistenti.
