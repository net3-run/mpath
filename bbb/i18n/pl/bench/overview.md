Porównawcze wyniki (średnia geometryczna) na podstawie 9 heterogenicznych maszyn fizycznych (ta sama maszyna, ta sama częstotliwość, pozytywny wynik deterministycznej weryfikacji `parity`):

![Porównanie przyspieszenia ofuscacji bbb i wydajności wielu maszyn fizycznych](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Jednostka przepustowości: `MiB/s`, jednostka opóźnienia kodo-dekodowania w obiegu: `ns/op`:

| Bajty obciążenia | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Współczynnik przyspieszenia |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64               |             1454.0 |               146.8 |            42.0 |            415.7 |                       9.90x |
| 512              |             4663.7 |               199.9 |           104.7 |           2442.4 |                      23.33x |
| 1400             |             5030.4 |               203.2 |           265.4 |           6569.1 |                      24.75x |

Podsumowanie maszyny stanów terminala i multipleksowania portu współdzielonego (średnia geometryczna):

| Wskaźnik                                                 |        Średnia pomiarowa |
| ------------------------------- | -----------------------: |
| `bbb-term` analiza VT (200x60)                           |              144.4 MiB/s |
| `bbb-term` różnica ekranu / renderowanie ANSI            |        86.9 us / 63.1 us |
| `bbb-term` reakcja predykcji klawisza                    |               11.6 ns/op |
| `HioMpMux` forwardowanie portu współdzielonego (4 sesje) | 31.4 Kpps (31.81 us/pkt) |
| RTT klawisza pętli zwrotnej (P50 / P95)                  |           31.2 / 67.2 us |
| Opóźnienie przełączenia roamingu zmiany portu UDP        |                 260.9 us |
