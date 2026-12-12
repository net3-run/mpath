### ການປຽບທຽບ end-to-end ທ້ອງຖິ່ນ

ສະພາບແວດລ້ອມການປະເມີນ: Apple M2 Max (12 ແກນ, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Throughput ສະຕຣີມ

ໜ່ວຍໃນຕາຕະລາງແມ່ນ `MiB/s`, ຄ່າສູງຍິ່ງດີ. ອັດຕາສ່ວນທຽບແມ່ນຄ່າຂອງ implementation ປັດຈຸບັນຫານດ້ວຍຄ່າຂອງ benchmark ທີ່ກົງກັນ:

| Implementation  | stream | ທຽບ mpath | ທຽບ tcp | ທຽບ quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latency ໄປ-ກັບ

ໜ່ວຍໃນຕາຕະລາງແມ່ນ `µs`, ຄ່າຕ່ຳຍິ່ງດີ:

| Implementation  | P50 | P95 | ທຽບ mpath P50 | ທຽບ mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

ຄຳສັ່ງສ້າງຜົນຄືນໃໝ່:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

ຂໍ້ມູນຕົ້ນສະບັບ: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Hot path ພາຍໃນ

ເວລາປະເມີນ: 2026-12-01; Apple M2 Max (12 ແກນ, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy ແລະ page pool

ໜ່ວຍ latency ໃນຕາຕະລາງແມ່ນ `ns`, ໜ່ວຍ throughput ແມ່ນ `GiB/s`.

| ເສັ້ນທາງ                    |   latency |  throughput |
| ----------------------- | -----: | ----: |
| GRO zero-copy ແບບແບ່ງປັນ 44 segment    |  187.2 | 302.0 |
| GRO ແບບກັອບປີ 44 segment          | 1590.4 |  35.6 |
| Page pool seal/open 1380 B   |  183.6 |   7.0 |
| Heap ແບບກັອບປີ seal/open 1380 B |  179.3 |   7.2 |

Throughput ຂອງ GRO ຄຳນວນຕາມຈຳນວນ byte ທີ່ຖືກ slice ຫຼື ກັອບປີ, ບໍ່ລວມການປະມວນຜົນ protocol ຕໍ່ມາ; ເສັ້ນທາງ page pool ແລະ heap ລວມ seal/open ເຕັມໜຶ່ງຄັ້ງ.

#### Timer wheel

ໜ່ວຍເວລາລວມໃນຕາຕະລາງແມ່ນ `ns`, ເວລາຕໍ່ session ຄຳນວນໂດຍແບ່ງເວລາລວມດ້ວຍຈຳນວນ session.

| ຈຳນວນ session |    ເວລາລວມ | ຕໍ່ session |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP ແລະ TCP

ໜ່ວຍ latency ໃນຕາຕະລາງແມ່ນ `µs`, ໜ່ວຍ throughput ແມ່ນ `MiB/s`.

| ພື້ນຖານ                 |  ເວລາຕັ້ງໜ້າ |  ປະລິມານ |
| -------------------- | ----: | ----: |
| UDP 64×1380 batch send/receive | 352.0 | 239.3 |
| TCP loopback round-trip 1380 B  |  37.2 |  70.8 |

#### ວິທີການປະເມີນ

GRO ເສັ້ນທາງ zero-copy ຈະ slice ແບບ jumbo frame 44 segment, ເສັ້ນທາງກັອບປີຈະກັອບປີ byte ຕົວເມືອນກັນ; ເສັ້ນທາງ page pool ແລະ heap ລ້ວ seal/open 1380 byte ເຕັມໜຶ່ງຄັ້ງ. UDP benchmark ສົ່ງ datagram ຂະໜາດ 1380 byte ຈຳນວນ 64 ແພັກຕໍ່ຮອບ ແລະ ຮັບຄືນທັງໝົດ; TCP benchmark ຕັ້ງ loopback ບໍລິການ round-trip ໜຶ່ງຄັ້ງ; timer wheel ຕັ້ງ 1, 64, 1024, 10000 session ແຕ່ລະຄັ້ງ upsert ແລະ ສະແກນ expiry.

#### ສ້າງຜົນຄືນໃໝ່

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
