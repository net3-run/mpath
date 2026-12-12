# Κατατάξη συμπεριφοράς NAT και κωδικοποίηση/αποκωδικοποίηση STUN

`mpath-nat` είναι βιβλιοθήκη καθορισμού NAT χωρίς I/O: τακτοποιεί τις διευθύνσεις απεικόνισης που προκύπτουν από ανιχνεύσεις STUN σε 9 τύπους συμπεριφοράς NAT και, βάσει της μετατόπισης της θύρας, κρίνει αν το συμμετρικό NAT είναι προβλέψιμο και αν μπορεί να πραγματοποιηθεί άμεσο hole punching.

Το ίδιο crate παρέχει επίσης κωδικοποίηση/αποκωδικοποίηση πακέτων δέσμευσης STUN σύμφωνα με το RFC 5389, ανάλυση πακέτων απεικόνισης θυρών NAT-PMP και PCP, καθώς και EWMA και υπολογισμό καθυστέρησης αντιστάθμισης για επαναχρησιμοποίηση σε ταυτόχρονες ανιχνεύσεις.

## Χρήση και διεπαφή

```rust
//! Παρουσίαση της κωδικοποίησης/αποκωδικοποίησης πακέτων δέσμευσης STUN και της κατάταξης συμπεριφοράς NAT.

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

  // Κωδικοποίηση αιτήματος και ανάγνωση της απάντησης, επαλήθευση της συνέπειας του FINGERPRINT και των πεδίων
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Δημιουργία απάντησης που περιέχει τη διεύθυνση απεικόνισης και αποκωδικοποίησή της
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

  // Καθορισμός της συμπεριφοράς NAT βάσει των παρατηρήσεων: η απεικόνιση παραμένει αμετάβλητη και δεν λήφθηκε απάντηση αλλαγής IP/θύρας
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

Ο πλήρης κώδικας βρίσκεται στο [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Απαρίθμηση με 9 τιμές, ευθυγραμμισμένη με το RFC 5780 και με συμμετρικό NAT προβλέψιμου βήματος:

- `OpenInternet`: η δημόσια διεύθυνση του τοπικού συστήματος συμπίπτει με τη διεύθυνση απεικόνισης.
- `NoPat`: δημόσιο IP, αλλά η θύρα αναγράφεται σε αναλογία 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: κωνικά NAT με απεικόνιση ανεξάρτητη από το σημείο-τερματικό, που διαφέρουν ως προς τους όρους φιλτραρίσματος εισερχόμενης κυκλοφορίας.
- `Symmetric`: η θύρα απεικόνισης αλλάζει ανάλογα με τη διεύθυνση προορισμού και η μετατόπιση δεν είναι προβλέψιμη.
- `SymUdpFirewall`: επιτρέπει μόνο προορισμούς για τους οποίους υπάρχει ήδη καταγεγραμμένη εξερχόμενη κίνηση· η ίδια η απεικόνιση δεν αλλάζει ανάλογα με τον προορισμό.
- `SymmetricEasyInc`, `SymmetricEasyDec`: η θύρα μεταβάλλεται κατά σταθερό θετικό/αρνητικό βήμα, είναι προβλέψιμη και μπορεί να χρησιμοποιηθεί για port spraying.

Βοηθητικές συναρτήσεις κρίσης: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Για τη σειριοποίηση χρησιμοποιούνται τα `as_u8` / `from_u8` και υλοποιούνται τα `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` λαμβάνει όλες τις ακατέργαστες παρατηρήσεις μιας ανίχνευσης:

- `local_addr`: η τοπική διεύθυνση δέσμευσης.
- `mapped_primary`: η εξωτερική διεύθυνση που αναφέρει το κύριο σημείο-τερματικό STUN.
- `mapped_other`: η απεικόνιση που προκύπτει όταν το ίδιο τοπικό socket απευθύνεται σε ένα δεύτερο σημείο-τερματικό STUN.
- `mapped_stun_li`: πολλαπλές ανεξάρτητες απεικονίσεις STUN, καταγεγραμμένες κατά τη σειρά των ερωτημάτων.
- `recv_change_ip_port`, `recv_change_port`: αν έφτασαν τα πακέτα απάντησης αλλαγής IP/αλλαγής θύρας του RFC 5780.
- `port_sample_li`: οι θύρες απεικόνισης που προκύπτουν από διαδοχικές δέσμευσεις και χρησιμοποιούνται για την εξαγωγή του βήματος.

`NatClassifier::classify(&input)` επιστρέφει το `NatReport { nat, mapped, stride }`. Το `stride` είναι το εξαχθέν βήμα θύρας· αν δεν μπορεί να εξαχθεί, είναι 0.

### Πακέτα STUN

`StunReq` αντιπροσωπεύει ένα Binding Request και περιέχει τα πεδία 12 byte `tx_id`, `change_ip`, `change_port` και `add_fingerprint`. Το `encode_to(&mut buf)` γράφει το πακέτο και επιστρέφει το μήκος του, ενώ το `decode_from(pkt)` επαληθεύει το magic cookie και το FINGERPRINT. Το `StunResp` περιέχει δύο προαιρετικά σημεία-τερματικά, το `mapped` και το `other`, και διαθέτει τις ίδιες διεπαφές κωδικοποίησης/αποκωδικοποίησης.

### Απεικόνιση θυρών

- `MapRequest` + `MapProtocol`: το `encode_natpmp` δημιουργεί αίτημα NAT-PMP, ενώ το `encode_pcp` δημιουργεί αίτημα PCP.
- `decode_natpmp_map` / `decode_pcp_map`: αναλύουν την απάντηση και επιστρέφουν το `MapLease` ή το `PcpMapResponse`.
- `renew_after_sec`: υπολογίζει τον χρόνο ανανέωσης βάσει της διάρκειας μίσθωσης.

### Εκτίμηση καθυστέρησης

`EwmaRtt` συγχωνεύει επιτυχημένα δείγματα με το `record_ok(rtt_us)` (α με τιμή 1/4), εφαρμόζει εκθετική υποχώρηση στο `record_fail(now_ns)` για είσοδο σε περίοδο αδράνειας και ελέγχει με το `in_cooldown` αν η περίοδος αδράνειας εξακολουθεί να ισχύει.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` παίρνει το p75 των RTT, το πολλαπλασιάζει επί 1,5 και το περιορίζει εντός των δοσμένων ορίων, ώστε να χρησιμοποιηθεί ως καθυστέρηση αντιστάθμισης για ταυτόχρονες αιτήσεις· αν δεν υπάρχουν δείγματα, επιστρέφει το `fallback`.

### Σχετικά crates

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ανάγνωση/εγγραφή δυαδικών δεδομένων και `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): επιλογή στρατηγικής hole punching με βάση τα αποτελέσματα της κατάταξης.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): προσομοίωση πύλης NAT με 9 καταστάσεις.
