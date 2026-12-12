# Προσαρμοστικό στρώμα μεταφοράς πολυδιαδρομής βασισμένο στο hio

Το `mpath-hio` συνδέει τις συνεδρίες του sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) με το runtime του [hio](https://atomgit.com/net3/hio).

Ένα έργο reactor κατέχει την κατάσταση της συνεδρίας, πολλαπλά έργα αποστολής/λήψης οδηγούν τις υποκείμενες συνδέσεις, και οι αποστολείς δια-νήματος επικοινωνούν με τον reactor μέσω φραγμένων χειριδίων τμημάτων. Αυτό το crate εκτελεί μόνο προσαρμογή: πισωθηνή σελίδων zero-copy, φορείς UDP/TCP, πολυπλήξωση κοινής θύρας και κύριος punch, χωρίς να επανεκτελεί το runtime και τον προγραμματισμό του hio.

## Σύγκριση επιδόσεων

${ ./bench/overview.md }

## Χρήση και διεπαφή

```rust
//! Επίδειξη δημιουργίας συνεδρίας πολυδιαδρομής UDP με διπλή σύνδεση στο runtime του hio και μεταφοράς μιας ροής.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Ο διακομιστής δένει δύο συνδέσεις UDP στην θύρα 0· η θύρα καταλαμβάνεται πραγματικά μετά το accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Ο πελάτης δένει δύο συνδέσεις στην ίδια διεύθυνση και δημιουργεί συμμετρικές δύο διαδρομές με τις πραγματικές διευθύνσεις του διακομιστή
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Ανοίγει μια ταχεία ροή με τάξη, μετά την αποστολή κλείνει αμέσως τη φορά εγγραφής με FIN
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("Λήφθηκαν {} bytes", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Ο πλήρης κώδικας είναι διαθέσιμος στο [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` και `LocalSlabPool`

Το `SlabPage` είναι επαναχρησιμοποιήσιμη σελίδα από το νήμα-τοπικό arena, το `SLAB_CAP` είναι 2 KiB. Υλοποιεί το `mpath_link::OwnedBuf` και καταγράφει τον διαθέσιμο χώρο με έναν δείκτη κεφαλής:

- `clear` / `copy_from` / `try_copy_from`: επαναχρήση της ίδιας μνήμης για εγγραφή νέου περιεχομένου.
- `reserve_head` / `advance` / `unadvance`: προσθήκη/αφαίρεση κεφαλής in-place στη σύνδεση, χωρίς μετακίνηση φορτίου.
- `prepare_for_rx` / `prepare_len`: διαμόρφωση μήκους και γραφίμου διαστήματος πριν τη λήψη.

`LocalSlabPool::new(prealloc)` προκαταχωρεί το arena, `take` λαμβάνει τη σελίδα προεπιλογής, `take_for(cap)` λαμβάνει τη μικρότερη σελίδα που χωράει `cap`, `SlabPage` επιστρέφει άμεσα στη δεξαμενή κατά το `Drop`, `trim_idle_rss` επιστρέφει τις φυσικές σελίδες στο σύστημα κατά την αδράνεια.

### Φορείς UDP και TCP

Το `HioUdpLink` περιέχει ένα ρυθμισμένο UDP socket, υλοποιώντας το `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: ένα socket ή ακολουθιακό pool θυρών.
- `bind_reuse_port`: κοινή θύρα για πολλαπλούς worker σε πολλαπλούς πυρήνες, με κατανομή ανά ροή από τον kernel.
- Κατά την κατασκευή, ανίχνευση GSO και Linux `UDP_GRO`· το `with_mtu` υπερανοίγει το διαδιδόμενο MTU διαδρομής.
- Το `set_ttl` ορίζει το TTL IPv4 ή τα hops IPv6, το `set_ecn` εναλλάσσει τον εξερχόμενο ECN.

`TcpLink` παρέχει αξιόπιστη ροή με πλαισίωση `[u16_be μήκος | φορτίο]`, δηλώνει `LinkCaps::RELIABLE_STREAM` και υποστηρίζει πλαισιωμένη αποστολή και λήψη μέσω κεφαλίδας 2 βύτων αποθεματικής και προσαρμοστικού ενδιάμεσου μνήμης `BytesMut` με μηδενική αντιγραφή (συμπεριλαμβάνεται και `recv_frame_bytes_mut` για άμεση αποκοπή ελεγχόμενων πλαισίων `BytesMut`). Το `connect` ιδρύει τη σύνδεση, τα `connect_reuse` και `sim_open_reuse` υποστηρίζουν ταυτόχρονο άνοιγμα TCP, ενώ τα `TcpListener::bind` και `accept` αποδέχονται συνδέσεις. Τα `TcpError` και `TcpResult` συνοψίζουν τα σφάλματα.

### `HioMpConn` και `HioMpListener`

Το `HioMpConn` είναι χειρίδιο σύνδεσης μονής συνεδρίας, ο υποκείμενος reactor συνεχίζει την εκτέλεση μέχρι το κλείσιμο:

- `connect(link_li, peer_addr_li, cfg)`: σήμανση πελάτη, οι διαδρομές δημιουργούνται ζευγάρια ως `(link, peer_addr)`.
- `listen(link_li, cfg)`: ο διακομιστής δημιουργεί συνεδρία σε ήδη δεμένη σύνδεση.
- `from_punched(role, path_li, cfg)`: άμεση χρήση του `PunchedPath` που προέκυψε από punch, διατηρώντας αντιστοίχιση 1:1 τοπικού/απομακρυσμένου.
- `handle()`: απόκτηση `&MpShardHandle` για δια-πυρήνα worker.
- `local_addr_li()`: διεύθυνση δεσμού της υποκείμενης σύνδεσης.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: hot-προσθήκη διαδρομής σε συνεδρία σε λειτουργία.
- `path_delivered_li()` / `path_rx_byte_li()`: σωρευτικά bytes acked / RX ανά διαδρομή.
- `telemetry()`: μη-καταχόμενο χειρίδιο ανάγνωσης telemetry.
- `into_handle()`: καταναλώνει το χειρίδιο, λαμβάνει το `MpShardHandle` για δια-νήματος μετακίνηση.

Το `HioMpListener::plan(addr, port_cnt, cfg)` καταγράφει μόνο σχέδιο δεσμού, κατά το `accept` δένει τη θύρα μέσα στο runtime του hio και επιστρέφει `HioMpConn<HioUdpLink>` διακομιστή. Το `plan_addr_li` επιτρέπει επαναχρήση συγκεκριμένης διεύθυνσης.

### Κοινό χειρίδιο συνεδρίας `MpSessionHandle`

Το `HioMpConn` και το `MuxSessionHandle` ανακτούν μέσω `Deref` το `MpSessionHandle`, οι μέθοδοι ροής, datagram, χειραψίας και στατιστικών υλοποιούνται μόνο μία φορά:

- `open_stream` / `send` / `recv`: αξιόπιστη ροή.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: μη-αξιόπιστα datagrams.
- `close`: ευγενικό κλείσιμο.
- `wait_established` / `is_established`: αναμονή ή ερώτηση ολοκλήρωσης χειραψίας.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: στατιστικά και στιγμιοτύποι διαδρομής.
- `handle()`: απόκτηση `MpShardHandle`.

### `MpShardHandle`

Φραγμένο χειρίδιο μεταξύ δια-πυρήνα coroutine και reactor, υποστηρίζοντας `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, αποστολή/λήψη datagrams και `close`. Απόφευγε τη μεταφορά κατάστασης συνεδρίας `Rc<RefCell<_>>` εκτός του νήματος reactor.

### `HioMpMux` και `MuxSessionHandle`

Το `HioMpMux` ανακυκλώνει κοινή θύρα UDP και μία θύρα ακρόασης TCP με κριτήριο το obfuscated ID συνεδρίας:

- `new(udp_li, tcp_listener_li)`: εκκίνηση μονόνημα multiplexer.
- `register(key, cfg)`: εγγραφή συνεδρίας με `ObfsKey`, επιστροφή `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: προσάρτηση φορέα roaming ή fallback σε υπάρχουσα συνεδρία.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: ερωτήματα διαχείρισης.
- `send_punch`: αποστολή obfuscated πακέτου punch exploration από το κοινό UDP socket.
- `dial_mux_tcp`: σήμανση στην κοινή θύρα ακρόασης TCP του αντίπαλου και ολοκλήρωση ταυτοποίησης.

Το `MuxSessionHandle` είναι χειρίδιο μονής συνεδρίας εγγεγραμμένο στο `HioMpMux`:

- `session_id()`: αριθμός εγγραφής της συνεδρίας.
- `path_cnt()`: τρέχον πλήθος διαδρομών καταχωρημένων μέσω του multiplexer.
- Οι υπόλοιπες μέθοδοι ροής, datagram, χειραψίας και στατιστικών ανακτούν μέσω `Deref` το `MpSessionHandle`.

Το `mux_driver_cfg`, το `mux_runtime_builder` και το `tcp_rx_cap` παρέχουν συνιστώμενες ρυθμίσεις διακομιστή.

### Κύριος punch

Το `HioPunchHost` υλοποιεί το `PunchHost` του [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), παρέχοντας δεσμό UDP, pool θυρών, ταυτόχρονο άνοιγμα TCP, ύπνο και ρολόι, επιτρέποντας στις στρατηγικές punch να εκτελούνται άμεσα σε πραγματικά sockets.

Το `ObfsPunchHost::new(key, dir_client)` προσθέτει επιπλέον στρώμα [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), επιτρέποντας σε όλες τις στρατηγικές punch να λειτουργούν διαφανώς σε obfuscated συνδέσεις. Το `new_aead256` χρησιμοποιεί κατευθυντικό κλειδί AES-256-GCM.

### Συναφείς crates

- [hio](https://atomgit.com/net3/hio): υποκείμενο asynchrone runtime completion-based και socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): μηχανή καταστάσεων πρωτοκόλλου πολυδιαδρομής.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): αφαίρεση σύνδεσης και traits buffers.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): obfuscation και wrapping AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): στρατηγικές και συντονισμός punch.

## Λεπτομέρειες αξιολόγησης επιδόσεων

${ ./bench/detail.md }
