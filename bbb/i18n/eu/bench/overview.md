9 makina fisiko heterogeneoren (maiztasun bereko makina berean, `parity` egiaztapen determinista pasa) batez besteko geometrikoaren konparazio-emaitzak:

![bbb obfuszio azelerazioa eta multzo-gilako makina fisikoen errendimendu-konparazioa](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Irteera-abiaduraren unitatea `MiB/s` da, eta joan-etorri kodetze-deskodatze atzerpenarena `ns/op`:

| Karga-byteenak | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Azelerazio-faktorea |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64             |             1454.0 |               146.8 |            42.0 |            415.7 |               9.90x |
| 512            |             4663.7 |               199.9 |           104.7 |           2442.4 |              23.33x |
| 1400           |             5030.4 |               203.2 |           265.4 |           6569.1 |              24.75x |

Terminalaren egoera-makinaren eta portu partekatuen bideztatuaren laburpena (batez besteko geometrikoa):

| Metrika                                              | Neurtutako batez bestekoa |
| ------------------------------- | -----------------------: |
| `bbb-term` VT analisia (200x60)                      |               144.4 MiB/s |
| `bbb-term` pantaila-desberdintzak / ANSI errendatzea |         86.9 us / 63.1 us |
| `bbb-term` tekla aurreikuspenaren erantzuna          |                11.6 ns/op |
| `HioMpMux` 4 sesiotako portu partekatuen aurrerapena |  31.4 Kpps (31.81 us/pkt) |
| Loopback tekla RTT (                                 |
| UDP ibilaldi-portu aldaketaren atzerpena             |                  260.9 us |
