Koha e vlerësimit: 2026-12-01; Apple M2 Max (12 bërtheza, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Koha sipas mënyrave

Njësia në tabelë: `ns/op`, çdo më e vogël është më e mirë.

| Mënyra    | Mesatarja |
| --------- | ---: |
| Highspeed |      83.1 |
| Smooth    |      54.5 |
| Balanced  |      45.2 |

### Metoda e vlerësimit

Cdo mënyrë fillimisht ngrohet me 200 pake, RTT 40 ms, ngarkesë 1200 bajte deri në gjendje të qëndrueshme, pastaj matet një ACK, një `decision` dhe një `on_sent_at`. Treh mënyra përdorin të njëjtat hyrje, për të shmangur devijimin nga gjendja e rrugës dhe sekuenca e mostrave.

### Riprodhimi

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
