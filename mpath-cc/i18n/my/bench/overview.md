တစ်စက်တွင် Criterion microbenchmark (Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`)။ မျက်နှာပြင်တစ်ခုစီသည် ACK enqueue တစ်ကြိမ်၊ ပို့ဆောင်ရောင်းချမှုတစ်ကြိမ်နှင့် ပို့ဆောင်ချိန်စတင်သတ်မှတ်ချက်တစ်ကြိမ်ကို ပြီးဆုံးစေသည်:

![mpath-cc congestion mode သက်သင့် decision time တစ်ကြိမ်](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

ယူနစ်ကွက်အတွင်း `ns/op`၊ နည်းပါးလေလည်း ပိုကောင်းသည်:

| Mode      | Mean |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
