### Jämförelse från ände till ände på lokal maskin

Testmiljö: Apple M2 Max (12 kärnor, 64 GiB), macOS aarch64; paritet `0x325c8c49406cb3d4`.

#### Strömthroughput

Enheten i tabellen är `MiB/s`, där ett högre värde är bättre. Den relativa faktorn är den aktuella implementationen dividerad med motsvarande baslinjeimplementation:

| Implementation  | stream | Relativt mpath | Relativt tcp | Relativt quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Tur-och-retur-fördröjning

Enheten i tabellen är `µs`, där ett lägre värde är bättre:

| Implementation  | P50 | P95 | Relativt mpath P50 | Relativt mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Kommando för återskapning:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Ursprungsdata: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Interna heta vägar

Testtid: 2026-12-01; Apple M2 Max (12 kärnor, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nollkopiering och sidpool

Enheten för fördröjning i tabellen är `ns`, enheten för throughput är `GiB/s`.

| Väg                    |   Fördröjning |  Throughput |
| ----------------------- | -----: | ----: |
| GRO delad nollkopiering 44 segment    |  187.2 | 302.0 |
| GRO kopiering 44 segment          | 1590.4 |  35.6 |
| Sidpool seal/open 1380 B   |  183.6 |   7.0 |
| Heapkopiering seal/open 1380 B |  179.3 |   7.2 |

GRO-throughputen beräknas utifrån antalet byte som delas upp eller kopieras, exklusive efterföljande protokollhantering; både sidpool- och heapvägen inkluderar en fullständig seal/open.

#### Tidsstyrt hjul

Enheten för total tid i tabellen är `ns`, tiden per session är genomsnittet fördelat på antalet sessioner.

| Antal sessioner |    Total tid | Per session |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP och TCP

Enheten för fördröjning i tabellen är `µs`, enheten för throughput är `MiB/s`.

| Baslinje                 |  Fördröjning |  Throughput |
| -------------------- | ----: | ----: |
| UDP 64×1380 batchsändning och -mottagning | 352.0 | 239.3 |
| TCP loopback tur och retur 1380 B  |  37.2 |  70.8 |

#### Testmetod

Den delade GRO-vägen delar endast upp ett överpaket på 44 segment, kopieringsvägen kopierar samma byte; både sidpool- och heapvägen utför en fullständig seal/open på 1380 byte. UDP-baslinjen skickar 64 datagram på 1380 byte per omgång och tar emot dem alla; TCP-baslinjen utför en tur och retur över en loopback-anslutning; det tidsstyrda hjulet utför en upsert och en utgångsscanning vid 1, 64, 1024 respektive 10000 sessioner.

#### Återskapning

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
