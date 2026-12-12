# Δαγκελιώδεις σύνδεσμοι χωρίς περιβάλλον εκτέλεσης

Ορίζεται για το επίπεδο μεταφοράς ένα μοντέλο σύνδεσμου αποσυνδεδεμένο από την υλοποίηση socket: τα `LinkAddr` / `LinkMeta` περιγράφουν τη διεύθυνση, το MTU και τις δυνατότητες, ενώ τα `AsyncLink` / `OwnedBuf` περιγράφουν ασύγχρονη αποστολή-λήψη με επιστροφή ιδιοκτησίας.

Η μηχανή πολλαπλών διαδρομών επιλέγει τον σύνδεσμο βάσει του `LinkAddr` και αποφασίζει για παρτιδοποίηση, GSO, ECN και ανίχνευση MTU βάσει του `LinkCaps`, χωρίς να χρειάζεται να γνωρίζει αν το υποκείμενο είναι UDP, TCP, διαμετακόμιση ή βρόγχος μνήμης.

Η μορφή γραμμής υλοποιείται από το [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)· ο ασύγχρονος οδηγός μπορεί να συνδεθεί με το [hio](https://atomgit.com/net3/hio).

## Χρήση και διεπαφές

```rust
//! Παρουσιάζει τη δημιουργία και την αμφίδρομη κωδικοποίηση-αποκωδικοποίηση των `LinkAddr` και `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Μετά την κωδικοποίηση, η αποκωδικοποίηση από τον ίδιο buffer ανακατασκευάζει πλήρως τη διεύθυνση.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Κατά τη δέσμευση του σύνδεσμου συμπληρώνεται μία φορά η στατική μετα-πληροφορία.
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` και `LinkMeta`

Το `LinkAddr` χρησιμοποιεί ενιαία διάταξη για διάφορους τύπους διευθύνσεων σύνδεσμου: `kind`, `port_hint`, 16 byte `ip` (τα IPv4 αποθηκεύονται ως `::ffff:a.b.c.d`) και `scope_id`, με κωδικοποίηση σταθερού μήκους `ADDR_WIRE_LEN` byte.

Το `unspec(kind)` δημιουργεί διεύθυνση κατόχου θέσης· το `loopback_v4(port)` κατασκευάζει τη διεύθυνση IPv4 βρόγχου `127.0.0.1`, για δοκιμές και δοκιμές αναφοράς σε βρόχο· τα `from_socket_addr` / `from_tcp_addr` κατασκευάζουν διεύθυνση από `SocketAddr`· το `to_socket_addr` επιστρέφει αποτέλεσμα μόνο για διευθύνσεις UDP/TCP· το `is_v4_mapped` ελέγχει προθήκη απεικόνισης IPv4.

Τα `is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ελέγχουν αν η διεύθυνση είναι καθολικά διαδρομίσιμη, αποκλείοντας ιδιωτικά τμήματα, CGNAT, Fake-IP, βρόχους, τοπικές διευθύνσεις συνδέσμου και τεκμηριωμένες διευθύνσεις· τα `mpath-pubip` και `mpath-doh` επαναχρησιμοποιούν αυτό το σύνολο ελέγχων.

Το `LinkMeta` είναι περιγραφή που δεν αλλάζει μετά τη δέσμευση: αριθμός σύνδεσμου `id`, τύπος `kind`, δυνατότητες `caps`, ανώτατο όριο ανά πακέτο `mtu`, μέγιστος αριθμός τμημάτων GSO `gso_max_seg` και τοπική διεύθυνση `local`.

### Προαιρετική κωδικοποίηση IP

Τα `encode_opt_ip(ip, w)` / `decode_opt_ip(r)` χρησιμοποιούν 1 byte αναγνωριστικό οικογένειας (`0` / `4` / `6`) + 4/16 byte διεύθυνσης για κωδικοποίηση προαιρετικών ακροδομών IPv4/IPv6, για επαναχρησιμοποίηση στα μηνύματα επιπέδου ελέγχου των `bbb` και `msync`.

### `LinkKind` και `LinkCaps`

Το `LinkKind` καλύπτει τα `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` και `Custom`· τα `is_udp` / `is_tcp` / `is_socket` χρησιμοποιούνται για διακλάσεις.

Το `LinkCaps` είναι bit δυνατοτήτων `u16`:

- `BATCH_SEND` / `BATCH_RECV`: παρτιδοποιημένη αποστολή και λήψη.
- `GSO` / `GRO`: αποφόρτιση τμημάτων κατά την αποστολή και συσσωμάτωση κατά τη λήψη.
- `ECN`: ανάγνωση και εγγραφή ετικετών ECN.
- `IPV6`: σύνδεσμος IPv6.
- `LOCAL_ONLY`: διαθέσιμο μόνο τοπικά.
- `RELIABLE_STREAM`: φορέας αξιόπιστης διατεταγμένης ροής, παρακάμπτει επανασπορά σε επίπεδο πακέτου και έλεγχο συμφόρησης.
- `MULTIPLEX_RELAY`: μορφή πλαισίων πολλαπλής χρήσης διαμετακόμισης.
- `MAY_FRAGMENT`: δεν εγγυάται μη διαμερισμός, παρακάμπτει ανίχνευση MTU προς τα πάνω.

### `RxMeta`

Μετα-πληροφορίες ολοκλήρωσης λήψης: `len` έγκυρα byte, `src` διεύθυνση απομακρυσμένου τέρματος, `gso_seg` αριθμός συσσωματωμένων τμημάτων, `ecn` bit ECN, `head` αρχική μετατόπιση καθαρού κειμένου και `buf_idx` δείκτης υποδοχής. Το `plain` κατασκευάζει προεπιλεγμένη τιμή χωρίς πληροφορίες αποφόρτισης.

### `AsyncLink` και `OwnedBuf`

Το `OwnedBuf` είναι αφηρημένη αναπαράσταση ιδιοκτησίας για δεξαμενικό buffer: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (επιστρέφει `false` αν η χωρητικότητα δεν επαρκεί), `truncate`, `capacity`, καθώς και προαιρετικά `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. Το `Vec<u8>` υλοποιεί ήδη αυτό το trait.

Το `AsyncLink<B: OwnedBuf>` δεν δένεται σε περιβάλλον εκτέλεσης, τα future που επιστρέφει δεν φέρουν περιορισμό `Send`:

- `meta`: επιστρέφει `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: μετά την αποστολή/λήψη επιστρέφει το buffer, αποδίδει `(αποτέλεσμα, buf)`.
- `recv_meta_from(buf)`: συνοδεύεται από `RxMeta`· το `recv_meta_bytes` λαμβάνει απευθείας σε `BytesMut`, back-end που δεν το υποστηρίζει επιστρέφει `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: μη αποκλειστικές γρήγορες διαδρομές, `None` υποδηλώνει `WouldBlock` ή μη υποστήριξη.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: κράτηση κεφαλίδας, συσκευασία επιτόπου και αποστολή ήδη προετοιμασμένου buffer.
