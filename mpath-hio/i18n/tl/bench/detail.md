### Lokal na end-to-end na paghahambing

Environment ng pagsusuri: Apple M2 Max (12-core, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Throughput ng stream

Yunit sa talahanayan: `MiB/s`; mas mataas ang halaga, mas maganda. Ang relative na multiplier ay ang kasalukuyang implementasyon na hinati sa kaukulang baseline na implementasyon:

| Implementasyon  | stream | relative sa mpath | relative sa tcp | relative sa quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latency ng round trip

Yunit sa talahanayan: `µs`; mas mababa ang halaga, mas maganda:

| Implementasyon  | P50 | P95 | relative sa mpath P50 | relative sa mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Mga command para i-reproduce:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Orihinal na data: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Panloob na hot path

Oras ng pagsusuri: 2026-12-01; Apple M2 Max (12-core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy at page pool

Yunit ng latency sa talahanayan: `ns`; yunit ng throughput: `GiB/s`.

| Path                    |   Latency |  Throughput |
| ----------------------- | -----: | ----: |
| GRO shared zero-copy, 44 na segment    |  187.2 | 302.0 |
| GRO copy, 44 na segment          | 1590.4 |  35.6 |
| Page pool seal/open, 1380 B   |  183.6 |   7.0 |
| Heap copy seal/open, 1380 B |  179.3 |   7.2 |

Ang throughput ng GRO ay kinakalkula batay sa bilang ng byte na na-slice o nakopya, hindi kasama ang kasunod na pagproseso ng protocol; ang mga path ng page pool at heap ay parehong nagsasama ng isang kumpletong seal/open.

#### Timed wheel

Yunit ng kabuuang oras sa talahanayan: `ns`; ang oras bawat session ay hinahati nang pantay ayon sa bilang ng mga session.

| Bilang ng session |    Kabuuang oras | Bawat session |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP at TCP

Yunit ng latency sa talahanayan: `µs`; yunit ng throughput: `MiB/s`.

| Baseline                 |  Latency |  Throughput |
| -------------------- | ----: | ----: |
| UDP 64×1380 batch send/receive | 352.0 | 239.3 |
| TCP loopback round trip, 1380 B  |  37.2 |  70.8 |

#### Paraan ng pagsusuri

Ang shared path ng GRO ay nag-si-slice lamang ng 44 na superpacket; ang copy path ay kumokopya ng parehong bilang ng byte. Ang mga path ng page pool at heap ay parehong nagsasagawa ng isang 1380-byte na seal/open. Sa bawat round ng UDP baseline, nagpapadala ng 64 na 1380-byte na datagram at kinukuha ang lahat; sa TCP baseline, nagsasagawa ng isang round trip sa loopback connection; sa timed wheel, nagsasagawa ng isang upsert at isang expiration scan sa 1, 64, 1024, at 10000 na session.

#### Pag-reproduce

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
