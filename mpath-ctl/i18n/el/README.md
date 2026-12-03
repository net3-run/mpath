# Αποσυζευγμένα μηνύματα επιπέδου ελέγχου

Ορίζει την αφαίρεση των καναλιών εκκίνησης και σηματοδοσίας του επιπέδου ελέγχου. Το ανώτερο επίπεδο απλώς στέλνει και λαμβάνει φακέλους `ControlMsg` και διευθύνσεις `PeerEndpoint`, χωρίς να χρειάζεται να γνωρίζει NAT, διάτρηση ή τύπους επιπέδου δεδομένων· αν το υποκείμενο στρώμα αντικατασταθεί με SSH, αναμετάδοση ή προσαρμοσμένη μεταφορά, ο κώδικας του επιπέδου πρωτοκόλλου δεν αλλάζει.

Τα μηνύματα δρομολογούνται με βάση τον χώρο ονομάτων στον οποίο ανήκει το `kind` και το αίτημα και η απόκριση συσχετίζονται μέσω `req_id`· το ωφέλιμο φορτίο μπορεί να μεταφέρει οποιονδήποτε τύπο [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Χρήση και διεπαφή

```rust
//! Επίδειξη δύο καναλιών ελέγχου στη μνήμη που ανταλλάσσουν ControlMsg και κωδικοποιούν/αποκωδικοποιούν σημεία άκρου και ωφέλιμα φορτία.

use std::{
  cell::RefCell,
  collections::VecDeque,
  future::Future,
  pin::pin,
  ptr,
  rc::Rc,
  task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
};

use mpath_ctl::{
  ControlChannel, ControlMsg, Error, NS_SESSION, PeerEndpoint, Result, decode_payload,
  encode_payload_vec,
};

struct MemChannel {
  remote: PeerEndpoint,
  tx: Rc<RefCell<VecDeque<ControlMsg>>>,
  rx: Rc<RefCell<VecDeque<ControlMsg>>>,
}

impl ControlChannel for MemChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> Result<()> {
    self.tx.borrow_mut().push_back(msg.clone());
    Ok(())
  }

  async fn recv(&self) -> Result<ControlMsg> {
    self.rx.borrow_mut().pop_front().ok_or(Error::Closed)
  }

  async fn close(&self) -> Result<()> {
    Ok(())
  }
}

// Waker χωρίς ενέργεια: το future του καναλιού μνήμης είναι πάντα άμεσα έτοιμο
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: ένα vtable κενής υλοποίησης δεν αποαναφέρει τον δείκτη data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("το κανάλι μνήμης δεν αναστέλλεται"),
  }
}

fn main() -> Result<()> {
  let a_to_b = Rc::new(RefCell::new(VecDeque::new()));
  let b_to_a = Rc::new(RefCell::new(VecDeque::new()));
  let cli = MemChannel {
    remote: PeerEndpoint::direct(b"node-b"),
    tx: Rc::clone(&a_to_b),
    rx: Rc::clone(&b_to_a),
  };
  let srv = MemChannel {
    remote: PeerEndpoint::direct(b"node-a"),
    tx: b_to_a,
    rx: a_to_b,
  };

  // Οποιοσδήποτε τύπος mpath-codec μπορεί να κωδικοποιηθεί ως ωφέλιμο φορτίο μηνύματος ελέγχου
  let payload = encode_payload_vec(&(7u32, "hi"))?;
  let msg = ControlMsg::new(*NS_SESSION.start(), 1, payload);
  assert!(msg.in_namespace(&NS_SESSION));

  block_ready(cli.send(&msg))?;
  let got = block_ready(srv.recv())?;
  let (id, text): (u32, String) = decode_payload(&got.payload)?;
  assert_eq!((id, text.as_str()), (7, "hi"));

  assert_eq!(srv.remote_endpoint(), &PeerEndpoint::direct(b"node-a"));
  block_ready(cli.close())?;
  Ok(())
}
```

### `ControlMsg`

Το `ControlMsg { kind, req_id, payload }` είναι ο μοναδικός φάκελος στο δίκτυο. Κωδικοποιείται ως `[u16 kind | u32 req_id | varint μήκος | payload]`, με μέγιστο ωφέλιμο φορτίο `MAX_MSG_PAYLOAD` (64 KiB)· αν ξεπεραστεί το όριο, επιστρέφεται σφάλμα.

Το `new(kind, req_id, payload)` κατασκευάζει μήνυμα· το `in_namespace(&RangeInclusive<u16>)` ελέγχει αν το `kind` εμπίπτει στον καθορισμένο χώρο ονομάτων.

### Χώροι ονομάτων

| Σταθερά         | Εύρος           | Χρήση                                                                   |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Χειραψία συνεδρίας και διαπραγμάτευση μεταδεδομένων πολλαπλών διαδρομών |
| `NS_PUNCH`      | 0x0100..=0x01FF | Ανταλλαγή ρυθμίσεων διάτρησης και συντονισμός ταυτόχρονου ανοίγματος    |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Διάτρηση πολλαπλών θυρών σε NAT κώνου                                   |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Πρόβλεψη βημάτων και σάρωση θυρών σε συμμετρικό NAT                     |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Ταυτόχρονο άνοιγμα TCP                                                  |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Προσαρμοσμένες επεκτάσεις εφαρμογής                                     |

### `PeerEndpoint` και `EndpointKind`

Το `EndpointKind` είναι `Direct`, `Relay`, `Ssh` ή `Custom(u8)` και δηλώνει το υποκείμενο δίκτυο του καναλιού ελέγχου εκκίνησης. Το `PeerEndpoint { kind, addr }` αποθηκεύει αδιαφανή byte διεύθυνσης· τα `new(kind, addr)`, `direct`, `relay`, `ssh` χρησιμοποιούνται για κατασκευή· το ανώτατο όριο διεύθυνσης είναι `MAX_ENDPOINT_LEN` (1024 byte).

### `ControlChannel`

Ένα ήδη εγκατεστημένο κανάλι ελέγχου χρειάζεται μόνο να υλοποιεί τέσσερις ασύγχρονες μεθόδους:

- `remote_endpoint()`: διεύθυνση του ομότιμου άκρου.
- `send(&ControlMsg)`: αποστέλλει ένα μήνυμα.
- `recv()`: λαμβάνει το επόμενο μήνυμα· όταν το κανάλι κλείσει, επιστρέφει `Closed`.
- `close()`: κλείνει το κανάλι.

Το future που επιστρέφεται δεν φέρει περιορισμό `Send` και μπορεί να χρησιμοποιηθεί απευθείας στο μοντέλο ενός νήματος ανά πυρήνα.

### Κωδικοποίηση και αποκωδικοποίηση ωφέλιμου φορτίου

- `encode_payload_vec(value)`: κωδικοποιεί απευθείας στον σωρό, χωρίς προσωρινό buffer.
- `decode_payload::<T>(payload)`: αποκωδικοποιεί ολόκληρο το ωφέλιμο φορτίο και απορρίπτει τα υπολειπόμενα byte.

### Σφάλματα

Το `Error` καλύπτει σφάλματα κωδικοποίησης/αποκωδικοποίησης `Codec`, σφάλματα I/O `Io`, προσαρμοσμένα σφάλματα `Custom`, κλειστό κανάλι `Closed`, υπέρβαση ορίου μήκους `TooLarge`, ασυμφωνία τύπου μηνύματος `UnexpectedKind { expected, got }` και υπέρβαση χρόνου `Timeout`.
