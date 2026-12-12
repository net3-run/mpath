# Προσδιοριστικό δίκτυο και προσομοιωτής NAT

`mpath-sim` εκτελεί πρωτόκολλα πολλαπλών διαδρομών αποκλειστικά στη μνήμη: εικονικό ρολόι προωθεί διακριτά γεγονότα, πύλη NAT 9 καταστάσεων καθορίζει χαρτογράφηση και φιλτράρισμα, οι σύνδεσμοι επιβάλλουν καθυστέρηση, απώλεια πακέτων και περιορισμό ρυθμού σύμφωνα με τη διαμόρφωση, και το ίδιο κώδικα εκτελεί σενάριο WAN λεπτών σε χιλιοστά του δευτερολέπτου με επαναλήψιμα αποτελέσματα.

Δεν δεσμεύεται σε πραγματικές κάρτες δικτύου ούτε εξαρτάται από ασύγχρονο περιβάλλον εκτέλεσης· μέσω του `SimWorld` εκθέτει κόμβους, socket, συνδέσμους και ξενιστές hole punching, ώστε μοναδιαία και επαναληπτικά τεστ να τα χειρίζονται απευθείας.

## Χρήση και διεπαφές

```rust
//! Παρουσιάζει την ολοκλήρωση χειραψίας και τη μετάδοση μιας ροής σε ένα προσδιοριστικό εικονικό δίκτυο.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Σταθερός σπόρος καθιστά την απώλεια πακέτων, τη διακύμανση και τον χρονισμό πλήρως επαναλήψιμους
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Δεσμεύει εικονικό socket και αποκτά τη δημόσια διεύθυνση του διακομιστή
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Προωθεί την εικονική ώρα κατά 2 ms κάθε φορά, μέχρι να ολοκληρωθεί η χειραψία και από τις δύο πλευρές
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Στέλνει μια ροή και την διαβάζει στην απέναντι πλευρά, τερματίζοντας τελικά με FIN
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Εικονικός χρόνος {:?} · λήφθηκαν {} byte", world.elapsed(), got.len());
  Ok(())
}
```

Ο πλήρης κώδικας βρίσκεται στο [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` δημιουργεί κλωνοποιήσιμο χειριστή κόσμου· ο ίδιος σπόρος και η ίδια ακολουθία ενεργειών παράγουν τα ίδια αποτελέσματα.

- `add_node` / `add_node_with_nat`: προσθέτει κόμβο και συμπεριφορά NAT, επιστρέφοντας το αναγνωριστικό κόμβου.
- `bind_socket` / `bind_socket_with_mtu`: δεσμεύει εικονικό UDP ή TCP socket σε κόμβο.
- `node_pub_addr`: λαμβάνει τη δημόσια διεύθυνση κόμβου μετά τη χαρτογράφηση NAT.
- `set_node_profile` / `set_socket_profile`: αντικαθιστά παραμέτρους συνδέσμου.
- `set_blackout` / `set_socket_blackout`: προσομοιώνει διακοπή συνδέσμου.
- `rebind_nat`: αναθέτει σε κόμβο νέο δημόσιο IP, καλύπτοντας σενάρια περιήγησης.
- `node_stat`: διαβάζει σωρευτικά στατιστικά αποστολής και λήψης, απωλειών πακέτων και μετρήσεων ECN.
- `now` / `elapsed` / `advance_by` / `step`: προωθούν την εικονική ώρα.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: λήψη πακέτων και πορεία κεφαλίδων ανά πακέτο.

### `LinkProfile`

Περιγράφει τα φυσικά και τα χαρακτηριστικά παρόχου ενός μονόδρομου συνδέσμου· οι προεπιλεγμένες τιμές αντιστοιχούν σε καθαρό σύνδεσμο 20 ms:

- `prop_delay`, `jitter`: καθυστέρηση διάδοσης και ομοιόμορφη διακύμανση.
- `bw_bps`, `queue_byte_cap`: εύρος ζώνης συμφόρησης DropTail και μέγιστο μέγεθος ουράς.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: μονοταχύτητα ή διταχύτητα δεξαμενή με μάρκες, με δυνατότητα απόρριψης πακέτων ή σήμανσης ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: ανεξάρτητη απώλεια πακέτων και διαδοχική απώλεια με μοντέλο Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: ασύνταξη και αιχμές καθυστέρησης βαριάς ουράς.
- `ack_compress_span`: συγχώνευση μικρών ACK.
- `blackout`, `block_udp`, `mtu`: διακοπή συνδέσμου, αποκλεισμός μόνο UDP και μαύρη τρύπα MTU διαδρομής.
- `codel_target`, `codel_interval`, `codel_ecn`: ενεργή διαχείριση ουράς CoDel.
- `tcp_rto`: αναμονή επανάληψης μετά από απώλεια τμήματος σε αξιόπιστο φορέα TCP.

`SimLinkStat` συνοψίζει τα byte και τα πακέτα ανά κατεύθυνση, τους λόγους απώλειας πακέτων (τυχαία, ουρά, δεξαμενή με μάρκες, NAT, MTU, CoDel, μαύρη τρύπα), τις σήμανσεις ECN και τον αριθμό επαναλήψεων TCP.

### `SimNat`

`SimNat` είναι πύλη πραγματικής κατάστασης που δρομολογεί σύμφωνα με `NatType`: διατηρεί χαρτογράφηση ανεξάρτητη από άκρο για κωνικό NAT, εκχωρεί θύρες ανά συνδυασμό προορισμού για συμμετρικό NAT και υλοποιεί αντίστοιχα φιλτράρισμα εισερχόμενων ανεξάρτητο από άκρο, εξαρτώμενο από διεύθυνση ή εξαρτώμενο από θύρα. Το `with_port_range` μπορεί να περιορίσει ή να διευρύνει το εύρος θυρών χαρτογράφησης, ώστε να δημιουργηθούν σενάρια αυστηρά συμμετρικού NAT.

### Εκτέλεση συνεδριών

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: προωθεί αποστολή, λήψη και χρονομετρητές μιας ζεύγους συνεδριών.
- `drive_flow_li(world, flow_li, step)`: προωθεί ταυτόχρονα πολλές ομάδες `SimFlow`, που μοιράζονται τον ίδιο κόμβο συμφόρησης.
- `run_pair(world, future_a, future_b, max_sim_dur)`: εκτελεί ταυτόχρονα αναφορές σε δύο future μέσα στην εικονική ώρα, κατάλληλο για ασύγχρονες διαδικασίες όπως hole punching.

### Hole punching και αναμετάδοση

`world.host(node_id)` επιστρέφει `SimPunchHost`, ο οποίος υλοποιεί `mpath_punch::PunchHost` και επιτρέπει σε πραγματικές στρατηγικές hole punching να εκτελούνται σε προσομοιωμένους κόμβους. `SimControlPair::new(world, ep_a, ep_b, one_way)` δημιουργεί ζεύγος καναλιών ελέγχου με καθυστέρηση διάδοσης, υλοποιώντας ταυτόχρονα `ControlChannel` και `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` προσθέτει κεφαλίδα `ChannelData` 4 byte σε οποιοδήποτε σύνδεσμο και αναμεταδίδει κίνηση ανάλογα με το κανάλι· τα `RelayQueue::push_drop_oldest` και `PushOutcome` παρέχουν ουρά περιορισμένου μεγέθους και στρατηγική απόρριψης, ενώ το `ChannelDataHdr` αναλαμβάνει κωδικοποίηση και αποκωδικοποίηση κεφαλίδας.

### Λήψη πακέτων και καταγραφές

`PcapWriter` μπορεί να γράψει αρχεία σε μορφή libpcap, ώστε να εξετάζονται εύκολα με Wireshark· το `SimPacketTrace` καταγράφει για κάθε αποσταλμένο μήνυμα τον κόμβο, τον τύπο πακέτου, τον αριθμό σειράς και το μήκος, ώστε να επαληθεύονται το επιπλέον κόστος και η αναλογία FEC.

### Σχετικά crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Η υπό δοκιμή συνεδρία sans-I/O.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Αφηρημένες αναπαραστάσεις συνδέσμων και ταμείων.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Ορισμοί τύπων NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Εκτέλεση στρατηγικής διαμπερούς σύνδεσης σε προσομοιωμένο υπολογιστή.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Υλοποίηση της ίδιας συνεδρίας σε πραγματικό περιβάλλον εκτέλεσης.
