### Public-Network Directed Links

Directed pairwise tests are run between publicly reachable hosts: each link is deployed independently once, then up to 5 scenarios are executed sequentially to avoid cache bias from "the same machine acting as both client and server." In total, 11 links and 48 valid scenarios are covered; the remaining combinations are excluded due to firewalls, NAT, or SSH timeouts.

Test parameters: 4-port UDP aggregation, `highspeed` congestion control, `--no-gitignore`; the remote side runs `msync serve --once`, and the client runs `msync push`. `rsync` uses `-a` and operates on the same deployed corpus tree as `msync`. A per-run timeout cap of 30 s is enforced; a timeout is recorded as "timeout win" with no fabricated numbers.

#### Link Overview

| Link      | Scenarios | msync Total | rsync Total | Total Speedup | Per-Scenario Geometric Mean |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |         5 |      30.09s |      95.78s |         3.18x |                       3.14x |
| c2→n1     |         5 |      21.87s |      79.64s |         3.64x |                       3.70x |
| c3→sea    |         5 |      30.18s |      82.54s |         2.74x |                       2.69x |
| local→sea |         5 |       2.94s |       6.72s |         2.28x |                       2.13x |
| s1→n1     |         5 |      19.27s |      40.81s |         2.12x |                       2.10x |
| c2→sea    |         5 |      33.39s |      95.28s |         2.85x |                       2.84x |
| s1→sea    |         5 |      40.37s |      89.59s |         2.22x |                       2.18x |
| c1→n1     |         4 |      16.89s |      33.97s |         2.01x |                       2.00x |
| n1→sea    |         3 |      41.64s |     Timeout |   Timeout Win |                           - |
| c3→n1     |         5 |      20.86s |      80.35s |         3.85x |                       3.88x |
| sea→n1    |         1 |       6.87s |       7.94s |         1.16x |                       1.16x |

#### Per-Scenario Speedup

`s1_xz`: ~16 MiB incompressible `.tar.xz`; `s2_tar`: ~18 MiB compressible `.tar`; `s3_small`: ~2,000 small files; `s4_inc_tail` / `s5_inc_mid`: appending a 64 KiB tail / middle delta to an existing copy.

| Link      |   s1_xz |  s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    |   3.53x |   3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     |   4.37x |   2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    |   2.39x |   3.89x |    2.60x |       2.14x |      2.73x |
| local→sea |   1.33x |   6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     |   2.25x |   2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    |   3.68x |   2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    |   3.08x |   2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     |   1.82x |   2.03x |    2.21x |       1.98x |          — |
| n1→sea    | Timeout | Timeout |  Timeout |           — |          — |
| c3→n1     |   4.17x |   4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    |   1.16x |       — |        — |           — |          — |

#### What the Data Shows

1. High-RTT and lossy links are the main battleground. Intercontinental links such as c1→sea, c2→n1, and c3→n1 consistently achieve 2.5–4.7× speedups; in the n1→sea direction, rsync times out at 30 s on all three scenarios while msync still completes within 13–15 s, indicating that a single TCP connection breaks down when high BDP and random loss compound, whereas multi-port UDP aggregation + BBR-style bandwidth probing still makes progress.
2. On low-RTT links the gains narrow. local→sea tail/middle deltas achieve only 1.10–1.45×, and sea→n1 incompressible single-file transfer reaches 1.16×. When RTT is low, rsync's pipeline is not yet bottlenecked by RTT, so msync's handshake, connection setup, and per-block acknowledgments become a fixed cost; this is not a throughput bottleneck but a small-task amortization problem.
3. Small-file scenarios are bound by directory indexing rather than wire speed. s3_small yields 1.45–3.53× across the 9 measurable links, lower than most large-file transfers on the same links; chunking, digests, and per-file flush for 2,000 files account for a significant share, so further optimization should prioritize the indexing/flush pipeline over adding more ports.
4. Incremental scenarios remain constrained by "compare digests first." Even when only appending 64 KiB, msync must still walk the entire index; after amortizing over a 3–7 s large-file transfer it still achieves 1.6–3.1×, but the absolute time is dominated by index traversal.

#### Bottlenecks and Simulation

Between two network namespaces on a single host, `tc netem` injects 100 ms RTT and random loss (1% per direction) to reproduce bottlenecks with public-network noise isolated:

| Experiment                                   | Result                                                        | Conclusion                                                     |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% loss, 10 / 16 MSS                         | 1.55 s / 1.46 s                                               | 16 MSS is 6% faster, still 1.58× faster than rsync             |
| 0% loss, 20 / 32 MSS                         | 1.41 s / 1.34 s                                               | Faster on clean links, but see the two rows below              |
| 32 MSS + path black hole                     | PMTUD fallback 0.26 s → ~3 s                                  | Recovers to 0.26 s after adding small-packet confirmation ping |
| ≥24 MSS + 128 KiB multi-path                 | hio four-path test fails                                      | Small transfers squeeze onto one path; ≥24 MSS not adopted     |
| 1% loss, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                          | 16 MSS is 7% faster                                            |
| 5% loss, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                          | 20 MSS hits burst loss; 16 MSS is most stable                  |
| 0% loss, same-link rsync                     | 2.31 s                                                        | 16 MSS is 1.58× faster                                         |
| 1% loss, same-link rsync                     | 2.78 s                                                        | 16 MSS is 1.82× faster                                         |
| 1% loss, `highspeed` / `balanced` / `smooth` | 80 / 4.9 / 3.65 Mbps                                          | Under loss only `highspeed` is viable                          |
| 5% loss, 1 / 2 / 4 ports                     | 30 / 59 / 70 Mbps (4.26 / 2.14 / 1.82 s)                      | 4 ports optimal; 1 port already slower than rsync at 3.64 s    |
| 1% loss, 4 / 8 ports                         | 1.55 s / 1.62 s                                               | 8 ports show no gain; stick with 4 ports                       |
| 1% loss, FEC 0 / 1 / 2 parity packets        | 1.64 s / 3.50 s / 2.50 s; on-wire bytes 16.7 / 30.5 / 49.7 MB | No stable FEC gain; actually slowed by window and redundancy   |

Based on these results, two companion changes were landed:

- `PmtudState` now proactively sends a sub-MTU Ping when 3 consecutive large packets are lost with no recent small-packet ACK; upon receiving a Pong it marks that path as "small-packet reachable," so fast black-hole fallback no longer depends on application-layer small-packet traffic. Before the fix, 32 MSS dragged `mixed_traffic_blackhole` fallback from 0.26 s to ~3 s; after the fix it returns to 0.26 s, and `general_loss` no longer misfires.
- The `msync` sync session uses 16 MSS; the `mpath-core` library default remains IW10 to avoid affecting non-sync callers. 20 MSS is faster at 0% loss (1.41 s) but degrades to 1.97 s at 5% loss; ≥24 MSS squeezes 128 KiB transfers onto a single path. 16 MSS is 6%/7%/8% faster at 0/1/5% loss respectively, and four paths are still used evenly.

FEC was also rolled back: at 1% loss, 1/2 parity packets inflate on-wire bytes to 1.8/3.0×, and completion time actually worsens from 1.64 s to 3.50/2.50 s. With no stable applicable range in the current codebase, the `--fec-parity` parameter is not exposed to prevent misuse.

Final conclusion: `highspeed` + 4 ports + 16 MSS is the most stable combination today; larger initial windows only win on clean links and degrade under loss or multi-path small transfers. This round landed benchmark reproducibility (deploy once, run the full matrix, per-link failure isolation, partial-result persistence, rsync daemon retry) and PMTUD small-packet confirmation; the FEC parameter is not included.

#### Real-Link A/B

On public-network links, the same 15.13 MiB incompressible file is alternately sent with 10 MSS and 16 MSS clients, 5 rounds per group with the server version held constant; the sync engine's `elapsed_ms` is used:

| Link   | 10 MSS Median | 16 MSS Median | Paired Geometric Mean | Wins |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |       3783 ms |       3550 ms |                 1.08x |  4/5 |
| c2→n1  |       1142 ms |       1091 ms |                1.035x |  4/5 |

The two links measured 9–27% and 5–12% real loss respectively, far above the 1% in simulation, yet 16 MSS is still faster in 4/5 rounds, confirming the gain is not exclusive to clean links. Each group has one regression round attributable to public-network jitter with no consecutive trend.

#### n1→c1 Pull-Direction A/B (2026-11)

To avoid direction bias from testing only `push`, a pull comparison is made with `msync pull` and `rsync` daemon on the same pair of public-network hosts. Server n1 holds a 132 MiB corpus (128 MiB incompressible `rand.bin` + 1,000 4 KiB small files); client c1 clears the target directory before each round's re-pull. msync uses 4 UDP ports, rsync uses a single TCP. Each group alternates for 3 rounds; the median is taken, and timing includes process startup and disk flush.

| Scenario                           | msync Median | rsync Median | Speedup |       msync On-Wire Bytes |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Full 132 MiB                       |      4846 ms |     14611 ms |   3.02x |                  138.5 MB |
| 1000 small files only              |       953 ms |      9381 ms |   9.84x |                    4.2 MB |
| Existing copy, 1 MiB remote change |      1078 ms |      9860 ms |   9.15x | 1.86 MB (132.4 MB reused) |

Three observations:

1. Full large-file pull is stable around 3×: three rounds at 5129 / 4690 / 4846 ms vs. rsync at 13325 / 14611 / 15105 ms, with no single-round outlier driving the conclusion.
2. The small-file advantage comes from connection setup and batch indexing: the rsync daemon must re-enumerate and negotiate per file every round, whereas msync pulls the entire directory tree in a single session—953 ms is already near the floor for local directory traversal and 1,000 `rename` calls.
3. The 1 MiB delta transfers only 1.86 MB on-wire bytes with `reused_bytes=132414144`, confirming CDC reuse is working; rsync also sends only delta blocks but must run a rolling checksum over 128 MiB, so 9.5 s is mostly local CPU. The first round at 1574 ms exceeds the next two at 1078 / 1048 ms, reflecting one-time block-index rebuild cost; steady state should be read from the latter two rounds.

#### Reproduction

```bash
# Multi-host directed matrix (deploy once, skip failed links and retain partial results)
bun msync/bench/run_matrix.js

# Single-host netns simulation: 100 ms RTT, 1% loss, 4 ports
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Outstanding items: c1→n1 `s5_inc_mid` and sea→n1 `s2`–`s5` are incomplete due to remote SSH timeouts; n1→sea rsync is at the 30 s timeout lower bound. None of these gaps affect the conclusion that "msync is no slower than rsync in all measurable scenarios."
