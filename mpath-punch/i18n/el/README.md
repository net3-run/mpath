# Συντονισμός NAT traversal ανεξάρτητος από το runtime

Το `mpath-punch` φέρει την ευθύνη για τη δημιουργία δύο διαδρομών μετά το NAT: ανταλλαγή τύπων NAT και υποψήφιων διευθύνσεων των δύο πλευρών, επιλογή στρατηγικής απευθείας σύνδεσης, κώνου, συμμετρικής ή διαμεσολάβησης, και παράδοση σύνδεσης έτοιμη για άμεση χρήση στη συνεδρία μετά την επιτυχή ανίχνευση. Όταν το UDP δεν είναι διαθέσιμο, μπορεί να χρησιμοποιηθεί ταυτόχρονο άνοιγμα TCP.

Το ίδιο το crate δεν αγγίζει socket ούτε ρολόι· όλο το I/O περνά μέσω του `PunchHost` και όλο το σήμα εισάγεται μέσω του `PunchSignal`. Έτσι, το ίδιο σύνολο στρατηγικών μπορεί να εκτελεστεί τόσο στο πραγματικό runtime `hio` του [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) όσο και στον ντετερμινιστικό προσομοιωτή [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Χρήση και διεπαφές

```rust
//! Παρουσιάζει την επιλογή στρατηγικής NAT traversal βάσει των τύπων NAT των δύο πλευρών και την επαλήθευση των μηνυμάτων ανίχνευσης.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Το κωνικό NAT έναντι προβλέψιμου συμμετρικού NAT χρησιμοποιεί πρόβλεψη θύρας της συμμετρικής πλευράς.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Το πακέτο ανίχνευσης έχει σταθερό μέγεθος 32 byte, με magic και επαλήθευση CRC32.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Η απέναντι πλευρά απαντά με Pong χρησιμοποιώντας το δικό της nonce.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Ο πλήρης κώδικας βρίσκεται στο [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Επιλογή στρατηγικής

Το `select_punch_method(local, remote)` μετατρέπει τους `NatType` των δύο πλευρών σε `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) και αναζητά στον πίνακα αποφάσεων για να προκύψει ο `PunchMethod`:

- `Direct`: Και οι δύο πλευρές βρίσκονται σε δημόσιο δίκτυο· γίνεται απευθείας σύνδεση.
- `Cone`: Μία από τις πλευρές είναι ανοικτή ή και οι δύο είναι κωνικές.
- `SymToCone`: Συνδυασμός κωνικού και συμμετρικού NAT.
- `BothEasySym`: Και οι δύο πλευρές διαθέτουν συμμετρικό NAT με προβλέψιμο βήμα.
- `TcpSimOpen`: Ο καλών επιλέγει ξεχωριστά τον `TcpPuncher` όταν η διαδρομή UDP δεν είναι διαθέσιμη· ο πίνακας αποφάσεων δεν επιστρέφει αυτή την τιμή.
- `RelayOnly`: Μία από τις πλευρές είναι άγνωστη ή σκληρά συμμετρική· επιτρέπεται μόνο η διαμεσολάβηση.

### `PunchProfile` και υποψήφιες διευθύνσεις

Το `PunchProfile` φέρει το `nat`, το προβλεπόμενο βήμα `stride`, το `nonce` για την επίλυση συγκρούσεων και έως και `MAX_CANDIDATE_CNT` στοιχεία `Candidate`. Κάθε `Candidate` αποτελείται από `LinkAddr`, προτεραιότητα και ένδειξη αν πρόκειται για ανακλαστική διεύθυνση. Υλοποιεί `Encode` / `Decode` και μπορεί να τοποθετηθεί απευθείας στο φορτίο μηνύματος ελέγχου.

### `PunchPacket`

Σταθερό πακέτο ανίχνευσης 32 byte: μετά το magic και την έκδοση ακολουθούν διαδοχικά ο `kind` (`Ping` / `Pong`), ο `flag`, το `session_token`, το `sender_nonce`, το `seq`, ενώ τα τελευταία 4 byte περιέχουν το CRC32.

- Το `ping(session_token, sender_nonce, seq)` δημιουργεί πακέτο ανίχνευσης.
- Το `pong(local_nonce)` δημιουργεί απάντηση.
- Το `encode_to(buf)` γράφει τα δεδομένα στο buf και επιστρέφει το μήκος.
- Το `decode_verify(pkt)` επαληθεύει το μήκος, το magic, την έκδοση και το CRC32.

### `PunchCoordinator`

Πλήρης διαδικασία συντονισμού ενός διανοίγματος NAT:

- Το `negotiate(signal, local, req_id)` ανταλλάσσει τα `PunchProfile`, καθορίζει τον `GlareRole` βάσει της τιμής του `nonce` και επιστρέφει το profile της απομακρυσμένης πλευράς, την επιλεγμένη μέθοδο και τον ρόλο.
- Το `run_strategy(peer_key, role, ctx, strategy)` εκτελεί τη στρατηγική υπό την προστασία των μηχανισμών υποχώρησης, μαύρης λίστας και αμοιβαίου αποκλεισμού για συμμετρικό NAT, επιστρέφοντας ένα `Vec<PunchedPath>`.

Το `resolve_glare` είναι ντετερμινιστική επίλυση σύγκρουσης ταυτόχρονης έναρξης. Το `PunchBackoff` εφαρμόζει εκθετική υποχώρηση ανάλογα με τον αριθμό των αποτυχιών, το `PunchBlacklist` μπλοκάρει προσωρινά την απομακρυσμένη πλευρά μετά από διαδοχικές αποτυχίες, ενώ το `SymPunchLock` διασφαλίζει ότι τη δεδομένη στιγμή εκτελείται μόνο ένα βαρύ NAT traversal συμμετρικού τύπου.

### Ενσωματωμένες στρατηγικές

- `ConePuncher`: Μετά την ανταλλαγή υποψήφιων διευθύνσεων, στέλνει πακέτα ανίχνευσης αμφίδρομα· κατάλληλο για κωνικό NAT.
- `SymPuncher`: Η `sym_to_cone()` για κωνικό έναντι συμμετρικού, η `both_easy_sym()` για δύο πλευρές με προβλέψιμο συμμετρικό NAT· στο εσωτερικό χρησιμοποιεί το `PortSpray` για εκτόξευση πακέτων γύρω από τις προβλεπόμενες θύρες.
- `TcpPuncher`: Επαναχρησιμοποιεί την ίδια τοπική θύρα για ταυτόχρονο άνοιγμα TCP και επαληθεύει τη σύνδεση.

Όλες υλοποιούν το `PunchStrategy` και παρέχουν τα `method`, `signal_range`, `initiate` και `respond`, τα οποία καλεί το `PunchCoordinator`.

### `PunchHost` και `PunchSignal`

Το `PunchHost` αφαιρεί το I/O και το ρολόι: κατανέμει/επαναφέρει αποθηκευτικούς χώρους, δένει UDP, δένει δεξαμενή θυρών, εκτελεί ταυτόχρονο άνοιγμα TCP, προκαλεί αναμονή, επιστρέφει την τρέχουσα ώρα, διαχειρίζεται ανακλαστικές διευθύνσεις και ρυθμίζει το TTL. Οι πραγματικές υλοποιήσεις βρίσκονται στα `HioPunchHost` και `ObfsPunchHost` του `mpath-hio`, ενώ η προσομοιωμένη υλοποίηση βρίσκεται στο `SimPunchHost`.

Το `PunchSignal` απαιτεί μόνο την αποστολή και τη λήψη `ControlMsg`. Το `CtlPunchSignal` μπορεί να προσαρμόσει οποιοδήποτε `mpath_ctl::ControlChannel` σε κανάλι σήματος.

### Σχετικά crates

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): Τύποι NAT και βήματα πρόβλεψης.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Μηνύματα ελέγχου και κανάλια σήματος.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Αφηρημένες αναπαραστάσεις συνδέσεων και διευθύνσεων.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Πραγματικός ξενιστής socket.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Οριστικός ξενιστής και προσομοίωση NAT.
