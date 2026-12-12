### Coimeas ceann-ri-ceann ionadail

Àrainneachd deuchainn: Apple M2 Max (12 chridhe, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Lìbhrigeadh srutha

An t-aonad sa chlàr `MiB/s`; mar as àirde an luach, 's ann as fheàrr. 'S e ioma-thaobh coimeasach an luach a th' anns an dearbh chur-iomairt air a roinn leis an dearbh chur-iomairt bunaiteach co-fhreagarrach:

| Cur-iomairt  | stream | coimeas ri mpath | coimeas ri tcp | coimeas ri quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Dàil siubhail air ais

An t-aonad sa chlàr `µs`; mar as lugha an luach, 's ann as fheàrr:

| Cur-iomairt  | P50 | P95 | coimeas ri mpath P50 | coimeas ri mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Orduigh ath-riochdachaidh:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Dàta thùsail: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Slighean teasa taobh a-staigh

Ùine deuchainn: 2026-12-01; Apple M2 Max (12 chridhe, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy agus pùl duilleagan

An t-aonad dàil sa chlàr `ns`, an t-aonad lìbhrigidh `GiB/s`.

| Slighe                    |   Dàil |  Lìbhrigeadh |
| ----------------------- | -----: | ----: |
| GRO co-roinnte zero-copy 44 earrann    |  187.2 | 302.0 |
| GRO lethbhreac 44 earrann          | 1590.4 |  35.6 |
| Pùl duilleagan seal/open 1380 B   |  183.6 |   7.0 |
| Lethbhreac heap seal/open 1380 B |  179.3 |   7.2 |

Tha lìbhrigeadh GRO air a chunntadh a rèir meud bhait-seataichean no lethbhreacan, gun phròiseasadh pròtacail às dèidh sin; tha an dà shlighe pùl duilleagan agus heap a' gabhail a-steach aon seal/open iomlan.

#### Cuairt chloig

An t-aonad airson ùine iomlan sa chlàr `ns`; thathar a' roinn ùine gach seisein gu cothromach a rèir àireamh nan seiseanan.

| Àireamh seiseanan |    Ùine iomlan | gach seisean |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP agus TCP

An t-aonad dàil sa chlàr `µs`, an t-aonad lìbhrigidh `MiB/s`.

| Bun-loidhne                 |  Dàil |  Lìbhrigeadh |
| -------------------- | ----: | ----: |
| UDP 64×1380 lìbhrigeadh is gabhail-bhataichean | 352.0 | 239.3 |
| TCP siubhal air ais cearcall 1380 B  |  37.2 |  70.8 |

#### Dòigh-obrach an deuchainn

Cha dèan an t-slighe co-roinnte GRO ach 44 earrann de phacaid ro mhòr a ghearradh; nì an t-slighe lethbhreac an aon àireamh de bhait a lethbhreacachadh. Nì an dà shlighe pùl duilleagan agus heap aon seal/open 1380 bait. Nì bun-loidhne UDP 64 deuchainn-dàta 1380 bait a lìbhrigeadh gach cuairt agus gabhaidh iad uile air ais; nì bun-loidhne TCP aon siubhal air ais air ceangal cearcall; nì cuairt chloig aon upsert agus sgrùdadh expiridh aig 1, 64, 1024 agus 10000 seiseanan fa leth.

#### Ath-riochdachadh

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
