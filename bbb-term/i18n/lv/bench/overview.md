Vienā datorā veikts Criterion mikroetalontests (Apple M2 Max (12 kodoli, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). VT parsēšanas caurlaidspēja 200×60 ekrānam:

![bbb-term – termināļa parsēšanas caurlaida pie dažādām slodēm](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Tabulas vienība: `MiB/s`, jo lielāks, jo labāk:

| Slodze              | Caurlaida |
| --------------- | -----: |
| Atkārtojoša SGR     |    1039,1 |
| Tīrs ASCII          |     700,3 |
| Sajaukta ANSI/UTF-8 |     673,0 |
| Ritināšanas slodze  |     507,5 |
| Tīrs CJK            |     315,8 |
| CJK sajaukts        |     206,3 |

Diferencēta kodēšana 19,7 µs, diferencēta dekodēšana 30,4 µs, ANSI renderēšana 27,5 µs, tastiņu prognoze 44,2 ns.
