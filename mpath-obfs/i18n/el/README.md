# Αμύθρευση και αποπολλαπλόδεσμευση πακέτων με βάση το `ihash`

Το `mpath-obfs` παρέχει ελαφριά αμύθρευση ροής, έλεγχο ακεραιότητας ετικέτας και οδική διαδρομή συνεδρίας `O(1)` σε κοινό θύρα για μεταφορά πολλαπλών διαδρομών· σε συνδυασμό με [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) περιβάλει απευθείας οποιαδήποτε ασύγχρονη διαδρομή zero-copy.

Το πρωτόκολλο παρέχει δύο σταθερά κεφαλαία πακέτου: η κατάσταση αμύθρευσης ροής `ihash` είναι 20 byte (`wire_sid(8) | nonce(8) | tag(4)`), η κατάσταση AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) είναι 32 byte (με επιπλέον ετικέτα αυθεντικοποίησης 16 byte), και και οι δύο υποστηρίζουν αποπολλαπλόδεσμευση συνεδρίας `O(1)` σε κοινό σταθερό θύρα.

## Σύγκριση απόδοσης

${ ./bench/overview.md }

## Χρήση και διεπαφές

```rust
//! Παρουσίαση in-place κλείσιμου πακέτου `ObfsKey`, εντοπισμού συνεδρίας `O(1)` και in-place εξάπακτου.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // In-place αμύθρευση κειμένου σε καθαρή μορφή και εγγραφή κεφαλαίου αμύθρευσης και ετικέτας ελέγχου στα πρώτα 20 byte
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Ο αποπολλαπλόδεσμης κοινής θύρας ανακτά αναγνωριστικό συνεδρίας σε `O(1)` χωρίς να κατέχει πλήρη κατάσταση συνεδρίας
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Επαλήθευση ετικέτας και in-place επαναφορά slice κειμένου σε καθαρή μορφή
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Πλήρης κώδικας στο [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` και διαμόρφωση πλαισίου

- `ObfsKey::from_uuid(uuid)`: παράγει αναγνωριστικό οδικής διαδρομής συνεδρίας, σπόρο ετικέτας και άλα nonce από 16-byte UUID συνεδρίας.
- `ObfsKey::peek_session_id(pkt)`: ανακτά `session_id()` από κεφαλαίο 20 byte χωρίς αποκρυπτογράφηση φορτίου.
- `seal_in_place` / `seal_into`: σε κατάσταση `ihash` παράγει nonce διάκρισης κατεύθυνσης, XOR keystream και 32-bit ετικέτα· όταν η `ObfsMode` ενεργοποιεί AEAD, παρέχονται επιπλέον `seal_aead_in_place`, `seal_aead256_in_place` και `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: επαληθεύει ID συνεδρίας και 32-bit ετικέτα και εκτελεί in-place αποαμύθρευση.
- `open_in_place_table`: πάνω από τους παραπάνω ελέγχους προσθέτει bit κατεύθυνσης και πίνακα replay πολλαπλών αποστολέων, κατάλληλο για επαναχρησιμοποίηση ενιαίου πίνακα στο server-side για διαδρομές περιπλάνησης της ίδιας συνεδρίας.

### Wrapper διαδρομής `ObfsLink`

Υλοποιεί το χαρακτηριστικό `AsyncLink<B>` του [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Οι διαδromes αποστολής/λήψης ολοκληρώνουν in-place επεξεργασία και επαλήθευση εντός του `OwnedBuf` που επιστρέφει ο καλώντας, χωρίς επιπλέον δέσμευση μνήμης στο heap.
- Το `recv_meta_bytes` εξάπτει απευθείας in-place πάνω σε `BytesMut`· τα GRO segments μοιράζονται την ίδια λήψη μνήμης· το `try_recv_mmsg` μετά από in-place επαλήθευση παρέχει zero-copy παράδοση μέσω `RxMeta::head` και `buf_idx`.
- Μέσω `new_aead`, `new_aead256`, `new_aead256_shared` και `new_aegis` μπορούν να ενεργοποιηθούν AES-128-GCM, κατευθυντικός AES-256-GCM με κοινό κυκλικό κλειδί ή AEGIS-128L, με αντίστοιχα `open_aead_in_place`, `open_aead256_in_place` και `open_aegis_in_place`.
- Όλοι οι κατασκευαστές ενεργοποιούν κατ' έλλειψη έλεγχο κατεύθυνσης και ολισθητικό παράθυρο replay 2048 bit· ο πίνακας replay αυξάνεται από 8 αποστολείς κατά ανάγκη, καλύπτοντας πολλαπλές διαδρομές και fan-out δοκιμών οπήσης στο server. Το `without_replay_guard` χρησιμοποιείται μόνο όταν το ανώτερο επίπεδο έχει ήδη ισοδύναμους ελέγχους.
- Όλοι οι κατασκευαστές αποδίδουν μέσω `getrandom` ανεξάρτητο 23-bit αναγνωριστικό αποστολέα σε κάθε διαδρομή, ώστε αδελφικές διαδρομές της ίδιας συνεδρίας να μη επαναχρησιμοποιούν nonce· το `with_tx_ctr` επεξεργάζεται μόνο τα κάτω 40 bit αριθμού σειράς πακέτου και επιστρέφει `mpath_link::Error::NonceExhausted` όταν εξαντληθεί.
- Διαπέραση `send_many` της βασικής διαδρομής και ικανότητας παρτίδα αποστολής Linux GSO.

## Λεπτομέρειες αξιολόγησης απόδοσης

${ ./bench/detail.md }
