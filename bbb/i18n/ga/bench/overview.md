Torthaí comparáide meán gheoiméadrach bunaithe ar 9 mheaisín fhisiceach éagsúl (an chairt chéanna ag an minicíocht chéanna, seiceáil `parity` dhíobhaineach arna réitigh):

![bbb Luasú scáthánaithe agus comparáid chumhachta iolraí mháshin fhisiceach](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Is é `MiB/s` an aonad srutha, agus is é `ns/op` an aonad moill chódaithe cúlghabháil:

| Bithchod álas | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Cóimheas luasa |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64            |             1454.0 |               146.8 |            42.0 |            415.7 |          9.90x |
| 512           |             4663.7 |               199.9 |           104.7 |           2442.4 |         23.33x |
| 1400          |             5030.4 |               203.2 |           265.4 |           6569.1 |         24.75x |

Achoimre ar an mheaisín stádais teirminéil agus ar iolrú port rannpháirteach (meán gheoiméadrach):

| Méid                                             |           Meán tomhaiste |
| ------------------------------- | -----------------------: |
| `bbb-term` Páirseáil VT (200x60)                 |              144.4 MiB/s |
| `bbb-term` Difríocht scáin / Cineáil ANSI        |        86.9 us / 63.1 us |
| `bbb-term` Freagairt tuar eochracha              |               11.6 ns/op |
| `HioMpMux` 4 seisiún seoladh port rannpháirteach | 31.4 Kpps (31.81 us/pkt) |
| RTT eochracha loibphile (P50 / P95)              |           31.2 / 67.2 us |
| Moill aistrithe rothail port UDP                 |                 260.9 us |
