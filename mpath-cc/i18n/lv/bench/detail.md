Laišanas laiks: 2026-12-01; Apple M2 Max (12 kodolu, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Režimu laiks

Vienības tabulā: `ns/op`; mazāks ir labāk.

| Režims    | Vidējais |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |

### Laišanas metode

Katru režimu vispirms silda 200 paketēm ar 40 ms RTT un 1200 baitu slodzi, līdz tiek sasniegts stabīls stāvoklis, pēc tam izmēra vienu ACK, vienu `decision` un vienu `on_sent_at`. Visi trīs režimi izmanto tu pašu ievades kopu, lai izvairītos no novirzēm, ko izraisītu ceļa stāvoklis un paraugu secība.

### Atkārtojamība

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
