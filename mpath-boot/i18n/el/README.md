# Διάτρηση διστρώματος και εκκίνηση multipath

`mpath-boot` απομονώνει τη ροή εγκατάστασης σύνδεσης των εφαρμογών multipath σε αυτόνομο στρώμα εκκίνησης: ανάκλαση STUN, παράλληλη διάτρηση τεσσάρων καναλιών δημόσιου/επικαλυπτικού/εσωτερικού δικτύου, αντίπαλη εκκίνηση UDP, ταυτόχρονο άνοιγμα TCP και μετέβαση με αλλαγή θύρας κατά διακοπής δικτύου, κοινόχρηστα από [msync](https://atomgit.com/net3/mpath/tree/main/msync) και [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Το υπόστρωμα χρησιμοποιεί [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) και [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Ο πελάτης ακολουθεί ταυτόχρονο fallback σύμφωνα με το RFC 8305: 200 ms μετά την εκκίνηση της διάτρησης UDP, γίνεται ταυτόχρονη κλήση σε όλους τους υποψήφιους TCP, ο πρώτος επιτυχής νικά, και όταν το UDP αποκλείεται δεν περιμένεται το πλήρες παράθυρο διάτρησης. Το προφίλ υποψηφίων σαράζει πρώτα τα τοπικά interfaces· αν δεν υπάρχει δημόσιο ή ULA IPv6, παραλείπεται το v6 STUN.

## Χρήση και διεπαφή

```rust
//! Παράδειγμα κατασκευής κοινοχρήστου προβολής θυρών, προφίλ υποψηφίων διστρώματος και φορέα plain/obfuscated.

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // Συνοπτική προβολή των τεσσάρων κοινών UDP lanes και της θύρας ακρόασης TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Κατασκευή προφίλ υποψηφίων διάτρησης για το ορατό IP του αντιπάλου, με εξαγωγή λίστας διευθύνσεων UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Κοινοχρηστός φορέας plain ή obfuscated zero-config για χρήση στη συνεχή εγκατάσταση σύνδεσης
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Φορείς μεταφοράς

- `PlainCarrier`: άμεση μεταφορά UDP/TCP σε καθαρό κείμενο μέσω `HioLink`.
- `ObfsCarrier`: εφαρμόζει `ObfsLink` σε κάθε υποδιαδρομή UDP/TCP, προσαρμοσμένο σε απομείξη (demux) κοινής θύρας.
- `AeadCarrier`: κατευθυντικός φορέας AES-256-GCM, δύο προγραμματισμοί κλειδιών επεκτείνονται μία φορά και μοιράζονται μέσω `Rc` σε όλα τα sockets διάτρησης.

### Πούλ θυρών και προφίλ υποψηφίων

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: δέσμευση παράλληλων καναλιών v4/v6 δημόσιου και επικαλυπτικού δικτύου, και ολοκλήρωση ανάκλασης STUN.
- `SharedBootPool`: απομνημονεία STUN mapping του daemon, τοπική προβολή καρτών δικτύου και θύρες ακρόασης· `fetch_refresh` / `apply_refresh` υποστηρίζουν lock-free παραρροϊκή ανανέωση στο βάθος.
- Μεταπίπτωση θύρας πύλης: κατά την εκκίνηση ανιχνεύεται η προεπιλεγμένη πύλη, και σύμφωνα με RFC 6886 NAT-PMP / RFC 6887 PCP ζητούνται ενοικίασεις UDP/TCP, με παραρροϊκή ανανέωση κατά τη διάρκεια της ενοικίασης και απελευθέρωση κατά την καταστροφή. Κάθε αίτηση φέρει σύντομο timeout· αν δεν υπάρχει πύλη ή σε περιβάλλον CI, η εκκίνηση δεν μπλοκάρεται.

### Σύνδεση, επαναχρήση και μετέβαση

- `boot_client_p2p` / `boot_server_p2p`: μονοσυνεδσιακή P2P διστρώματη εγκατάσταση σύνδεσης και θερμο συγκέντρωση διάτρησης στο βάθος.
- `boot_mux_client` / `mux_daemon_spray`: πολλαπλή obfuscated εγκατάσταση σύνδεσης σε κοινή daemon θύρα, συντονισμένη εκτόξευση συμμετρικού NAT και ταυτόχρονο άνοιγμα TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: μετά από αλλαγή δικτύου, ανιχνευση και μεταφορά υπάρχουσας multipath συνεδρίας με νέα θύρα UDP.
