Μικρο-βεντς Criterion σε μία μηχανή (Apple M2 Max (12 πύρηνοι, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Κάθε δείγμα εκτελεί μία ένταξη ACK σε ουρά, μία απόφαση αποστολής και ένα στιγμιοτυπο αποστολής:

![Καθυστέρηση απόφασης ανά τρόπο συμφόρησης mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Μονάδα στον πίνακα: `ns/op`, μικρότερο είναι καλύτερο:

| Τρόπος    | Μέσος όρος |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |
