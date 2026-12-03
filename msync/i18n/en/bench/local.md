### Local Loopback

The loopback link has no network latency or packet loss, making it suitable for observing protocol, hashing, and disk overhead. The test machine is an Apple M2 Max (12 cores, 64 GiB) running macOS 27.0.1; `msync` runs over four-port UDP loopback with `serve` and `sync`, and `rsync 3.5.2` performs local directory copies. Each group runs alternately five times and the median is taken; full SHA-256 checksums are verified before and after each transfer; debug logging is disabled.

`rsync` incremental uses `--no-whole-file --modify-window=-1` to avoid the default second-granularity mtime missing sub-second rewrites; `rsync` uses `--delete`, and `msync` uses `--no-gitignore` to align with `rsync`'s full-directory scope.

Full sync:

| Scenario                   | Files |     Data |   msync | rsync -a | Ratio |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Single-file mixed workload |  1002 | 1153 MiB | 1227 ms |  1645 ms | 1.34x |
| Small files                |  5000 |  9.6 MiB |  788 ms |   808 ms | 1.03x |
| Source repo                |  3009 | 62.5 MiB |  632 ms |   683 ms | 1.08x |
| Crate source               |  8227 |  425 MiB | 2682 ms |  2383 ms | 0.89x |

Peak memory:

| Scenario                   |   msync |   rsync |
| :------------- | ------: | ------: |
| Single-file mixed workload | 568 MiB | 9.2 MiB |
| Small files                |  26 MiB | 9.3 MiB |
| Source repo                |  74 MiB |  10 MiB |
| Crate source               |  85 MiB |  23 MiB |

Incremental sync, with 4 KiB modified in the largest file; in the single-file scenario an additional 1 MiB is modified:

| Scenario                   |       Changes |   msync | rsync -a | Ratio |
| :------------- | ------------: | ------: | -------: | -----: |
| Single-file mixed workload | 1 MiB + 4 KiB | 1131 ms |   927 ms | 0.82x |
| Source repo                |         4 KiB |   78 ms |   129 ms | 1.65x |
| Crate source               |         4 KiB |   72 ms |   199 ms | 2.76x |

In the single-file full-sync scenario, `msync` steady-state on-wire transfer is about 539 MiB, while `rsync` transfers the original 1153 MiB; compressible text shrinks dramatically after zstd, while incompressible random segments remain nearly the same size. In incremental scenarios, `msync` transfers only 24 to 62 KiB of chunk digests and changed chunks, with remaining chunks reused from the local prior file.

Loopback bandwidth is ample and latency is near zero, so `rsync`'s local incremental rebuild is already fast enough, making single-file incremental `msync` slower than `rsync`. On public-network links the incremental bottleneck is round-trip latency rather than local disk; in that case `msync`'s chunked transfer and local reuse are more advantageous—see the real public-network data in the previous section.

`msync`'s peak memory is higher than `rsync`'s, mainly due to `hio`'s receive page pool and `mpath`'s in-flight window. It is currently retained at the peak value; it can later be tightened based on path MTU and in-flight bytes.

Reproduction:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
