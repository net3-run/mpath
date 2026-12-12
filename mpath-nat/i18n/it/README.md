# Classificazione del comportamento NAT e codifica/decodifica STUN

`mpath-nat` è una libreria senza I/O per la determinazione del NAT: organizza gli indirizzi di mappatura ottenuti tramite rilevamento STUN in 9 tipi di comportamento NAT e, in base all'offset della porta, valuta se un NAT simmetrico sia prevedibile e se sia possibile effettuare direttamente il hole punching.

Lo stesso crate fornisce inoltre la codifica/decodifica dei pacchetti di binding STUN secondo RFC 5389, l'analisi dei pacchetti di mappatura delle porte NAT-PMP e PCP, oltre a EWMA e al calcolo della latenza di compensazione riutilizzabili per rilevamenti concorrenti.

## Utilizzo e interfacce

```rust
//! Dimostrazione della codifica/decodifica dei pacchetti di binding STUN e della classificazione del comportamento NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // Codifica una richiesta e rilegge la risposta per verificare la coerenza di FINGERPRINT e dei campi
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Costruisce una risposta contenente l'indirizzo di mappatura e la decodifica
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // Determina il comportamento NAT in base ai risultati osservati: la mappatura rimane invariata e non è stata ricevuta alcuna risposta con cambio di IP/porta
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

Il codice completo è disponibile in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumerazione a 9 valori, allineata a RFC 5780 e ai NAT simmetrici con passo prevedibile:

- `OpenInternet`: l'indirizzo pubblico locale coincide con l'indirizzo di mappatura.
- `NoPat`: IP pubblico, ma la porta viene riscritta in modo 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT a cono con mappatura indipendente dall'endpoint; la differenza risiede nelle condizioni di filtraggio in ingresso.
- `Symmetric`: la porta di mappatura varia in base all'indirizzo di destinazione e l'offset non è prevedibile.
- `SymUdpFirewall`: consente solo il traffico verso destinazioni già presenti nella cronologia delle uscite; la mappatura stessa non varia in base alla destinazione.
- `SymmetricEasyInc`, `SymmetricEasyDec`: la porta aumenta o diminuisce secondo un passo fisso, risultando prevedibile e utilizzabile per il port spraying.

Metodi di determinazione: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Per la serializzazione si usano `as_u8` / `from_u8`, con implementazione di `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` riceve tutte le osservazioni grezze di un singolo rilevamento:

- `local_addr`: indirizzo di binding locale.
- `mapped_primary`: indirizzo esterno riportato dall'endpoint STUN principale.
- `mapped_other`: mappatura ottenuta richiedendo un secondo endpoint STUN dallo stesso socket locale.
- `mapped_stun_li`: elenco di mappature STUN indipendenti registrate secondo l'ordine delle query.
- `recv_change_ip_port`, `recv_change_port`: indica se sono arrivati i pacchetti di risposta con cambio di IP/cambio di porta definiti da RFC 5780.
- `port_sample_li`: elenco delle porte di mappatura ottenute tramite binding sequenziali, utilizzato per dedurre il passo.

`NatClassifier::classify(&input)` restituisce `NatReport { nat, mapped, stride }`. `stride` indica il passo della porta dedotto; se non è possibile dedurlo, il valore è 0.

### Pacchetti STUN

`StunReq` rappresenta una Binding Request; i campi sono `tx_id` a 12 byte, `change_ip`, `change_port` e `add_fingerprint`. `encode_to(&mut buf)` scrive il pacchetto e ne restituisce la lunghezza, mentre `decode_from(pkt)` verifica il magic cookie e FINGERPRINT. `StunResp` contiene due endpoint opzionali, `mapped` e `other`, e offre le stesse interfacce di codifica/decodifica.

### Mappatura delle porte

- `MapRequest` + `MapProtocol`: `encode_natpmp` genera una richiesta NAT-PMP, mentre `encode_pcp` genera una richiesta PCP.
- `decode_natpmp_map` / `decode_pcp_map`: analizzano la risposta per ottenere un `MapLease` o un `PcpMapResponse`.
- `renew_after_sec`: calcola il tempo di rinnovo in base alla durata del lease.

### Stima della latenza

`EwmaRtt` aggrega i campioni validi tramite `record_ok(rtt_us)` (con alpha pari a 1/4); `record_fail(now_ns)` applica una backoff esponenziale entrando in fase di raffreddamento, mentre `in_cooldown` verifica se tale fase è ancora attiva.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` calcola il p75 dei RTT moltiplicandolo per 1,5 e lo limita entro l'intervallo specificato, utilizzandolo come latenza di compensazione per le richieste concorrenti; in assenza di campioni restituisce `fallback`.

### Crate correlati

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): lettura/scrittura binaria e `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): seleziona la strategia di hole punching in base ai risultati della classificazione.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simula un gateway NAT a 9 stati.
