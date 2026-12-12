# Μετάδοση μέσω επιφάνειας απομακρυσμένου ελέγχου

Το `mpath-ssh` υλοποιεί απευθείας το πρωτόκολλο SSHv2 πάνω στο ασύγχρονο runtime `hio`, χωρίς εξάρτηση από εξωτερικές υποδιαδικασίες `ssh` ή `tokio`. Μπορεί να εκκινεί τον διακομιστή στο απομακρυσμένο σύστημα και να μεταφέρει σήματα ελέγχου του [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) μέσω των τυπικών ροών εισόδου/εξόδου.

Υποστηρίζει ανταλλαγή κλειδιών με `curve25519-sha256`, κρυπτογράφηση με έλεγχο αυθεντικότητας `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` και `aes128-gcm@openssh.com`, επαλήθευση κεντρικών υπολογιστών μέσω διαμορφώσεων OpenSSH και `known_hosts`, καθώς και πιστοποίηση με `ssh-agent`, αρχεία κλειδιών και κωδικούς πρόσβασης.

## Χρήση και διεπαφές

```rust
//! Παρουσίαση: ανάλυση απομακρυσμένου στόχου, ανάγνωση κανόνων διαμόρφωσης OpenSSH, escape απομακρυσμένων εντολών και αρχικοποίηση `SshTarget`.

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshTarget, parse_remote_spec, parse_ssh_config,
  shell_quote,
};

fn main() -> aok::Result<()> {
  let spec = parse_remote_spec("deploy@edge.example.com:/data/assets");
  let RemoteSpec::Remote {
    user,
    host,
    port,
    path,
  } = spec
  else {
    return Err(aok::anyhow!("expected remote SSH spec"));
  };

  let config_txt = "\
Host edge.example.com
  HostName 203.0.113.10
  User ops
  Port 2222
  StrictHostKeyChecking accept-new
";
  let rule_li = parse_ssh_config(config_txt);
  let target = SshTarget::resolve_with_rules(
    &host,
    user.as_deref(),
    port,
    None,
    Some(HostKeyPolicy::AcceptNew),
    &rule_li,
  );
  assert_eq!(target.user, "deploy");
  assert_eq!(target.hostname, "203.0.113.10");
  assert_eq!(target.port, 2222);

  let _auth = SshAuthConfig::default();
  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  println!("target={} remote_cmd={}", target.hostname, remote_cmd);
  aok::OK
}
```

### Ανάλυση απομακρυσμένων στόχων

Το `parse_remote_spec` αναλύει τις μορφές `user@host:path`, `[ipv6]:path` και `ssh://`. Το `SshTarget` συνδυάζει το `~/.ssh/config` (συμπεριλαμβανομένων `ProxyJump` και `RequestTTY`) με παραμέτρους υπερισχύσεως της γραμμής εντολών και παράγει τον τελικό στόχο σύνδεσης.

### Πελάτης SSH και κανάλι εκτέλεσης

Το `SshClient` ολοκληρώνει τη χειραψία μετάδοσης μέσω ασύγχρονων ροών TCP του `hio`, υποστηρίζοντας πιστοποίηση με αρχεία κλειδιών, `ssh-agent` ή κωδικούς πρόσβασης (η έξοδος `Debug` του `SshAuthConfig` αποευαισθητοποιεί πλήρως τα δεδομένα· κατά την καταστροφή της συνεδρίας, τα υλικά κλειδιών AEAD, `Poly1305` και `PadRng` μηδενίζονται).

Το `SshExecChannel` ανοίγει απομακρυσμένο κανάλι εκτέλεσης πάνω σε μία σύνδεση και διαβάζει/γράφει αμφίδρομα τις τυπικές ροές σύμφωνα με παράθυρα byte· υποστηρίζει επαναληπτικές πολλαπλές διαδρομές `ProxyJump` (ανώτατο βάθος 8) και ανανέωση κλειδιών KEX κατά βούληση του πελάτη, ενεργοποιούμενη από μεταδιδόμενα byte ή διάρκεια. Σε strict-KEX, επαναφέρεται η αρίθμηση και διεγείρονται οι εκκρεμείς εργασίες. Η ενεργοποίηση της δυνατότητας `test-util` επιτρέπει την εξαγωγή επαναχρησιμοποιήσιμου υποκατάστατου `MockSshServer`.

### Κανάλι ελέγχου

- `SshControlChannel`: Δημιουργεί `ControlChannel` πάνω σε έναν ήδη πιστοποιημένο `SshExecChannel`, διαβάζει το προκαταρκτικό πλαίσιο `MPCTL1\n` και ανταλλάσσει μηνύματα ελέγχου [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) με προκαταρκτικό μήκος· όταν στο απομακρυσμένο σύστημα απουσιάζει το εκτελέσιμο αρχείο (κωδικός εξόδου 127), επιστρέφει σφάλμα με οδηγίες εγκατάστασης.
- `StdioControlChannel`: Υλοποίηση για τον διακομιστή, η οποία στέλνει και λαμβάνει μηνύματα ελέγχου [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) μέσω αγωγών τυπικής εισόδου/εξόδου, με προκαταρκτικό μήκος 4 byte σε big-endian.

### Πολιτική κλειδιού κεντρικού υπολογιστή

Το `HostKeyPolicy` ελέγχει τη συμπεριφορά επαλήθευσης υπογραφής του `~/.ssh/known_hosts`: το `Strict` απαιτεί αυστηρή αντιστοίχιση, το `AcceptNew` εμπιστεύεται το κλειδί την πρώτη φορά και το καταχωρίζει, ενώ το `Insecure` παραλείπει την επαλήθευση.
