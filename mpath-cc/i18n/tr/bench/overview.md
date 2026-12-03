Tek makine Criterion mikro-benchmarkı（Apple M2 Max（12 çekirdek, 64 GiB）, macOS arm64, `rustc 1.102.0-nightly`）. Her örnek bir ACK kuyruğa alma, bir gönderim kararı ve bir gönderim zaman damgası işlemini tamamlar:

![mpath-cc her tıkanıklık modu için tekil karar süresi](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Tabloda birim `ns/op`; ne kadar küçükse o kadar iyi:

| Mod       | Ortalama |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |
