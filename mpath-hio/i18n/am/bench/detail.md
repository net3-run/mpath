### አካባቢያዊ ማሽን ጫፍ-ከ-ጫፍ ምንጩ

የግምገማ አካባቢ፡ Apple M2 Max (12 ኮሮች፣ 64 GiB)፣ macOS aarch64፤ parity `0x325c8c49406cb3d4`።

#### የፍሰት ማረጋገጫ

በቅጹ መለኪያ `MiB/s` ነው፤ ዋጋው ከፍ ሲሆን ይበልጥ ይሻላል። አንጻራዊ ርክራቅ የአሁን implementation በተመጣጣኝ baseline implementation ሲካፈል ይገኛል፦

| implementation  | stream | አንጻራዊ mpath | አንጻራዊ tcp | አንጻራዊ quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### የround-trip latency

በቅጹ መለኪያ `µs` ነው፤ ዋጋው ትንሽ ሲሆን ይበልጥ ይሻላል፦

| implementation  | P50 | P95 | አንጻራዊ mpath P50 | አንጻራዊ mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

የማገገያ ትዕዛዞች፦

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

የመጀመሪያ ዳታ፡ [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json)።

### ውስጣዊ ሙቅ መንገዶች

የግምገማ ጊዜ፡ 2026-12-01፤ Apple M2 Max (12 ኮሮች፣ 64 GiB)፣ macOS arm64፣ `rustc 1.102.0-nightly`።

#### zero-copy እና page pool

በቅጹ የlatency መለኪያ `ns`፣ የthroughput መለኪያ `GiB/s` ነው።

| መንገድ                    |   latency |  throughput |
| ----------------------- | -----: | ----: |
| GRO ተጋራ zero-copy 44 segments    |  187.2 | 302.0 |
| GRO copy 44 segments          | 1590.4 |  35.6 |
| page pool seal/open 1380 B   |  183.6 |   7.0 |
| heap copy seal/open 1380 B |  179.3 |   7.2 |

የGRO throughput በተቀመጠ ወይም በተጋባ ማይቶች ይሰላል፣ ቀጣይ protocol ሥራ አይጨምርም፤ page pool እና heap መንገዶች ሁለቱም ሙሉ seal/open ያካትታሉ።

#### የተቀመጠ ዙረት

በቅጹ ጠቅላላ ማዳመጥ መለኪያ `ns` ነው፤ በእያንዳንዱ session ማዳመጥ በsession ቁጥር ይካፈላል።

| የsession ቁጥር |    ጠቅላላ ማዳመጥ | በእያንዳንዱ session |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP እና TCP

በቅጹ የlatency መለኪያ `µs`፣ የthroughput መለኪያ `MiB/s` ነው።

| መረጃ                 |  መደራረብ |  ማረጋገጫ |
| -------------------- | ----: | ----: |
| UDP 64×1380 batch send/receive | 352.0 | 239.3 |
| TCP loopback round-trip 1380 B  |  37.2 |  70.8 |

#### የግምገማ ዘዴ

የGRO ተጋራ መንገድ 44 jumbo segmentsን ብቻ ይቆራል፤ የcopy መንገድ ተመሳሳይ ማይቶችን ይገባል፤ page pool እና heap መንገዶች ሁለቱም አንድ ሙሉ 1380-byte seal/open ያጠናቅቃሉ። የUDP baseline በእያንዳንዱ ዙረት 64 የ1380-byte datagramsን ይላካል እና ሁሉንም ይተማጣል፤ የTCP baseline በloopback ትእራት ላይ አንድ round-trip ያጠናቅቃል፤ የተቀመጠ ዙረት በ1፣ 64፣ 1024፣ 10000 sessions ውስጥ አንድ upsert እና አንድ expiration scan ያከላላል።

#### ማገገያ

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
