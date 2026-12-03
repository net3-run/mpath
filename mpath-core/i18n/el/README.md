# Πολυδρομικό Αξιοπιστικό Πρωτόκολλο Μεταφοράς

Το `MpSession` είναι μηχανή καταστάσεων πολυδρομικής αποδοτικής μεταφοράς χωρίς I/O: ο κλητής εισηγεί τα δεχόμενα πακέτα δεδομένων και το `Instant` και εξάγει τα πακέτα προς αποστολή. Η χειροκίνη, ο αυτόνομος χώρος αριθμών πακέτων ανά διαδρομή, η εκλεκτική επαναμεταφορά διαμέσου διαδρομών, ο διαγώνισμα ροών και ο έλεγχος συμφόρησης ολοκληρώνονται εντός της μηχανής καταστάσεων.

Η ίδια συνεδρία επιλέγει ανά ροή το κανάλι αποστολής `Control` / `Highspeed` / `Smooth`, και κάθε διαδρομή συντηρεί δύο κανάλια ελέγχου συμφόρησης: υψηλής ταχύτητας και ομαλής· οι διαδρομές μπορούν να προστεθούν, να συνταξιοδοτηθούν, να αναληφθούν εκ του σύνεγγυς και να επαναδεσμευθούν, προορισμένες για πολλαπλά ελεγκτικά κάρτες δικτύου, περιπλάνηση και εναλλαγή σε σύμφορα.

Το κεντρικό τμήμα δεν εξαρτάται από ασύγχρονο χρόνο εκτέλεσης. Η μορφή καλωδίων επαναχρησιμοποιείται από το [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), οι αλγόριθμοι συμφόρησης από το [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), η ασύγχρονη οδήγηση στο [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) και στο [hio](https://atomgit.com/net3/hio).

## Απόδοση

${ ./bench/overview.md }

## Χρήση και Διεπαφή

```rust
//! Παράδειγμα δημιουργίας δύο τερματιστών `MpSession` χωρίς runtime σε ουρά loopback μνήμης, με ανταλλαγή δεδομένων.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Έξοδος πακέτων προς αποστολή του τρέχοντος γύρου, πακέτο-πακέτο στο αμυδρό
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // Ο server ορίζει προκαταρκτικά τοπική θύρα, ο client προσθέτει ενεργά τη διαδρομή του server
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Χειροκίνη επισκέψεων, μέχρι και τα δύο μέρη να είναι σε κατάσταση Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Άνοιγμα ταξινόμητης ροής υψηλής ταχύτητας, εγγραφή και ολοκλήρωση
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Οδήγηση επανασύστασης του αμυδρού, έξοδος πλήρους μπλοκ
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

Το `new(role, cfg, local_port_li, now)` δημιουργεί συνεδρία· τα `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` ερωτούν τη κατάσταση σύνδεσης.

Είσοδος δεδομένων: `on_datagram(path_id, &[u8], now)` και το zero-copy `on_datagram_bytes(path_id, Bytes, now)`, τιμή επιστροφής ο αριθμός καταναλωμένων μπετών. Έξοδος δεδομένων: `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, ή το `poll_transmit_into` του `TxSink` για εγγραφή εκ του σύνεγγυς στον пул μνήμης του κλητή. Το `next_timer(now)` επιστρέφει την επόμενη χρονική στιγμή οδήγησης.

Διεπαφή ροών: `open_stream(class, ordered)` δημιουργεί ροή, `queue_send` / `queue_send_or_return` εγγράφουν, `finish_stream` ολοκληρώνει την αποστολή, `poll_chunk` εξάγει `Chunk { stream, data, fin }`, `set_stream_class` επιτρέπει μεταβίβαση καναλιού εκ του σύνεγγυς σε ενεργή ροή.

Μη αποδοτικά πακέτα δεδομένων επίπεδου συνεδρίας εξυπηρετούνται από `max_datagram_payload`, `queue_datagram` και `poll_datagram`.

### Διαχείριση Διαδρομών

`add_path` / `add_path_with_caps` / `add_path_with_meta` προσθέτουν διαδρομή και επιστρέφουν τον αριθμό της. Το `add_path_with_meta` επιλέγει αρχικό MTU και όριο ανίχνευσης ανά οικογένεια διευθύνσεων: IPv4 από 1340 bytes, όριο 1472, IPv6 από 1200 bytes, όριο 1452, υποδείξεις γίγαντα πλαισιά μέχρι 8972. Με `MAY_FRAGMENT` παραλείπεται η ανίχνευση προς τα πάνω, αν υποστηρίζεται θρυμματισμός-μηδέν, το `on_path_emsgsize` συσφίγγει το ανώτερο όριο με μηδενικό RTT και μετά ανιχνεύει με πλατώ και βήματα πρόωρης διακοπής. Αν μικρά πακέτα περνούν αλλά μεγάλα χάνονται συνεχώς, καθορίζεται μαύρη τρύπα, μείωση σε 1200 και επαναανίχνευση με αποφυγή 3, 8, 15, 30 δευτερολέπτων.

- Το `add_path_at` αναλαμβάνει συνταξιοδοτημένο κομμάτι εκ του σύνεγγυς με νέα σύνδεση, διατηρώντας την κατάσταση αριθμών πακέτων της γραμμής.
- `retire_path` / `retire_stale_path` συνταξιοδοτούν ορισμένη ή μακροχρόνια ανώδεια διαδρομή, `free_path_slot_cnt` ερωτά τα ανακτήσιμα κομμάτια.
- Το `rebind_path` επαναδεσμεύει το αμυδρό μετά από αλλαγή διευθύνσεων, το `find_rebind_path` αναζητά διαδρομές επαναδεσμεύσης.
- Το `on_path_lost` σήμαίνει απώλεια διαδρομής, το `drain_path` κλείνει μετά την εκκένωση πακέτων σε διαδρομή.
- `register_peer_addr` / `is_known_peer` διατηρούν δεκτές διευθύνσεις αμυδρού, `observed_addr` / `announce_observed_addr` επεξεργάζονται παρατηρημένες διευθύνσεις NAT.

### Ροές, Συμφόρηση και Πακέτα Δεδομένων

Η `StreamClass` διακρίνει `Control` (σήμανση και καταλόγος), `Highspeed` (προμετωπικό μαζικό) και `Smooth` (υποβαθρό και χαμηλή καθυστέρηση)· η σειρά διαγώνισματος είναι `Control > Highspeed > Smooth`, το `Smooth` διατηρεί κατώτερο όριο κατάληψης. Το `set_congestion_mode(mode, now)` αλλάζει τον τρόπο `mpath-cc` για όλες τις μη αποδοτικές διαδρομές.

Η `PathState` είναι `Probe`, `Active`, `Standby`, `Draining`, `Closed`, το `is_live` καθορίζει αν μπορεί ακόμα να μεταφέρει φόρτος. Η `CloseReason` διακρίνει κανονικό κλείσιμο, χρόνο αναμονής, απασχόληση, σφάλμα πρωτοκόλλου, απόρριψη, ασυμβατότητα έκδοσης και ασυμβατότητα συνεδρίας.

### Παρακολούθηση

Το `stats()` επιστρέφει `SessionStats` με κατάσταση, αριθμό συνεδρίας, αριθμό διαδρομών, αριθμό ενεργών διαδρομών, παράθυρο και bytes σε διαδρομή, ρυθμό παράδοσης και ρυθμό pacing, ελάχιστο `srtt`, μέγιστη καθυστέρηση ουράς, χειρότερη αναλογία απωλειών, αριθμό επαναμεταδαμένων πακέτων, μνήμη λήψης και ουρά αποστολής.

Το `path_stat_into(&mut Vec<PathStat>)` συμπληρώνει λήψη ανά διαδρομή, πεδία: `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. Τα `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` παρέχουν μονό-element ερωτηματικά.

### Μορφή Καλωδίων και FEC

Η μονάδα `wire` εξάγει τύπους: κεφαφαίο 11 bytes, συνδυαστικά πλαίσια, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` και `PacketKind`, επιτρέποντας δημιουργία ή έλεγχο πακέτων αποκολλημένα από τη συνεδρία.

Η μονάδα `fec` εξάγει `FecEncoder`, `FecDecoder` και `FecParityFrame`, παρέχοντας ομαδική προωθημένη διόρθωση σφαλμάτων εκτός συνεδρίας· τα `fec_group_len` και `fec_parity_cnt` του `MpConfig` ελέγχουν την προεπιλεγμένη αναλογία εντός της συνεδρίας.

### Διαμόρφωση

| Πεδίο                              | Προεπιλεγμένη τιμή | Νόημα                                          |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472        | Αρχικό και ανώτερο MTU                         |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB     | Παράθυρο συνεδρίας                             |
| `path_max`                         | 32                 | Ανώτερο όριο διαδρομών                         |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16          | Καθυστέρηση και μείωση συχνότητας επιβεβαίωσης |
| `keepalive` / `idle_timeout`       | 15 s / 60 s        | Keepalive και χρόνος ανώδεια                   |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0              | Ομαδοποίηση FEC και αριθμός σωστικών πακέτων   |
| `cc`                               | Προεπιλεγμένο      | Διαμόρφωση ελέγχου συμφόρησης διαδρομής        |

## Λεπτομέρειες Αξιολόγησης Απόδοσης

${ ./bench/detail.md }
