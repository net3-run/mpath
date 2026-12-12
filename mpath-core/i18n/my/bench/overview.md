စက်တစ်လုံးတည်း Criterion microbenchmark (Apple M2 Max (core 12, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`)။ Data plane throughput:

![mpath-core ဒေတာပလိန်း ဟော့ပတ်လမ်း ဖြတ်သန်းနှုန်း](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

ဇယားအတွင်း ယူနစ်မှာ `GiB/s` ဖြစ်ပြီး၊ များလေလေ ကောင်းလေလေဖြစ်သည်:

| Workload                                                      | Throughput |
| ------------------------ | ----: |
| ဒေတာဖရိမ်ခေါင်း encode/decode                                 |      19.93 |
| 1 MiB လမ်းကြောင်း ၄ ခု out-of-order ပြန်စည်းခြင်း             |       6.99 |
| လမ်းကြောင်း ၄ ခု၊ ပက်ကက် 5% ဆုံးရှုံးမှု SACK ပြန်လည်ရယူခြင်း |       0.75 |

လုပ်ဆောင်ချက်တစ်ခုလျှင် - ဖရိမ်ခေါင်း encode/decode 60.8 ns၊ ACK encode/decode 104.0 ns; ပက်ကက် 1k loopback 1.07 ms (1.07 µs/ပက်ကက်)။
