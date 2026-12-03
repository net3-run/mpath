بازبنج میکروی Criterion تک‌ماشینه (Apple M2 Max (12 هسته، 64 GiB)، macOS arm64، `rustc 1.102.0-nightly`). هر نمونه یک‌بار صف‌نشاندن ACK، یک تصمیم ارسال و یک نشان‌زمان ارسال را انجام می‌دهد:

![هزینه زمانی هر تصمیم تک‌باری در حالت‌های ازدحام mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

واحد درون جدول `ns/op` است، هرچه کمتر بهتر:

| حالت      | میانگین |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |
