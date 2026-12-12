### Lokal na loopback

Walang network latency o packet loss ang loopback link, kaya ginagamit ito para obserbahan ang overhead ng protocol, hash, at disk. Ang test machine ay Apple M2 Max (12-core, 64 GiB), macOS 27.0.1; pinapatakbo ang `msync` sa loopback gamit ang apat na UDP port ng `serve` at `sync`, habang isinasagawa ng `rsync 3.5.2` ang pagkopya ng lokal na direktoryo. Bawat grupo ay pinapatakbo nang salitang-salit na 5 beses at kinukuha ang median; bago at pagkatapos ng transfer, isinasagawa ang buong SHA-256 verification, at naka-off ang mga debug log.

Para sa incremental sync, ginagamit ng `rsync` ang `--no-whole-file --modify-window=-1` upang maiwasan ang hindi pag-detect ng sub-second na pagsusulat dahil sa default na second-level na modification time; ginagamit ng `rsync` ang `--delete`, at ginagamit ng `msync` ang `--no-gitignore` para tumugma sa kumpletong direktoryo ng `rsync`.

Buhong sync:

| Senaryo           | Bilang ng file |   Dami ng data |   msync | rsync -a | Ratio ng oras |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Mixed load sa iisang file |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Maliliit na file |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Source code repo |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Crate source |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Peak memory:

| Senaryo           |   msync |   rsync |
| :------------- | ------: | ------: |
| Mixed load sa iisang file | 568 MiB | 9.2 MiB |
| Maliliit na file |  26 MiB | 9.3 MiB |
| Source code repo |  74 MiB |  10 MiB |
| Crate source |  85 MiB |  23 MiB |

Incremental sync, binago ang 4 KiB sa pinakamalaking file; sa senaryo ng iisang file, karagdagang 1 MiB ang binago:

| Senaryo           |        Dami ng pagbabago |   msync | rsync -a | Ratio ng oras |
| :------------- | ------------: | ------: | -------: | -----: |
| Mixed load sa iisang file | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Source code repo |         4 KiB |   78 ms |   129 ms |  1.65x |
| Crate source |         4 KiB |   72 ms |   199 ms |  2.76x |

Sa full sync ng iisang file, ang steady-state transfer ng `msync` ay humigit-kumulang 539 MiB, habang ang `rsync` ay nag-transfer ng buong 1153 MiB; ang mga compressible na text ay lubhang lumiit pagkatapos i-compress gamit ang zstd, habang ang mga non-compressible na random segment ay halos nanatili sa orihinal na laki. Sa incremental na senaryo, 24 hanggang 62 KiB lamang na chunk digest at changed block ang in-transfer ng `msync`; ang natitirang mga chunk ay muling ginamit mula sa lumang lokal na file.

Dahil sapat ang bandwidth ng loopback at halos zero ang latency, sapat na ang bilis ng lokal na incremental rebuild ng `rsync`, kaya mas mabagal ang `msync` kaysa sa `rsync` sa incremental transfer ng iisang file. Sa public network link, ang bottleneck sa incremental sync ay ang round-trip latency, hindi ang lokal na disk; sa ganitong sitwasyon, mas nakalamang ang block-based transfer at lokal na reuse ng `msync`, tulad ng makikita sa aktuwal na public network data sa nakaraang seksyon.

Mas mataas ang peak memory ng `msync` kaysa sa `rsync`, na pangunahin nagmumula sa receive page pool ng `hio` at sa in-flight window ng `mpath`. Sa kasalukuyan, itinakda ito batay sa peak; sa hinaharap, maaari itong bawasan ayon sa path MTU at in-flight bytes.

Reproduce:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
