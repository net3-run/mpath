### ဒေသတွင်း အစမှအဆုံး နှိုင်းယှဉ်မှု

စမ်းသပ်မှုပတ်ဝန်းကျင်：Apple M2 Max（12 core၊ 64 GiB），macOS aarch64；parity `0x325c8c49406cb3d4`။

#### စီးဆင်းမှု throughput

ဇယားတွင် ယူနစ် `MiB/s` ဖြစ်ပြီး တန်ဖိုးကြီးလေ ကောင်းလေဖြစ်သည်။ နှိုင်းရဆုတ်နှုန်းသည် လက်ရှိ implementation ကို သက်ဆိုင်ရာ baseline implementation ဖြင့် ခွဲထားသည်：

| implementation  | stream | mpath နှင့် နှိုင်း | tcp နှင့် နှိုင်း | quinn နှင့် နှိုင်း |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### အပြန်အလှန် latency

ဇယားတွင် ယူနစ် `µs` ဖြစ်ပြီး တန်ဖိုးငယ်လေ ကောင်းလေဖြစ်သည်：

| implementation  | P50 | P95 | mpath P50 နှင့် နှိုင်း | mpath P95 နှင့် နှိုင်း |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

ပြန်လည်အကောင်အထည်ဖော်ရန် အမိန့်：

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

မူလဒေတာ：[mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json)။

### အတွင်းပိုင်း hot path

စမ်းသပ်ချိန်：2026-12-01；Apple M2 Max（12 core၊ 64 GiB），macOS arm64၊ `rustc 1.102.0-nightly`။

#### zero-copy နှင့် page pool

ဇယားတွင် latency ယူနစ် `ns` ဖြစ်ပြီး throughput ယူနစ် `GiB/s` ဖြစ်သည်။

| လမ်းကြောင်း                    |   ကြာချိန် |  စီးဆင်းနှုန်း |
| ----------------------- | -----: | ----: |
| GRO မျှဝေ zero-copy 44 segment    |  187.2 | 302.0 |
| GRO ကူးယူ 44 segment          | 1590.4 |  35.6 |
| page pool seal/open 1380 B   |  183.6 |   7.0 |
| heap ကူးယူ seal/open 1380 B |  179.3 |   7.2 |

GRO throughput ကို slice သို့မဟုတ် ကူးယူထားသော ဘိုက်အရေအတွက်အလိုက် တွက်ချက်ပြီး နောက်ပိုင်း protocol handling များကို ထည့်သွင်းမထား။ page pool နှင့် heap path နှစ်ခုစလုံးတွင် တစ်ကြိမ် အပြည့်အဝ seal/open ပါဝင်သည်။

#### timer wheel

ဇယားတွင် စုစုပေါင်းကြာချိန်ယူနစ် `ns` ဖြစ်ပြီး session တစ်ခုချင်းစီကြာချိန်ကို session အရေအတွက်ဖြင့် ပျမ်းမျှခွဲထားသည်။

| session အရေအတွက် |    စုစုပေါင်းကြာချိန် | session တစ်ခုစီ |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP နှင့် TCP

ဇယားတွင် latency ယူနစ် `µs` ဖြစ်ပြီး throughput ယူနစ် `MiB/s` ဖြစ်သည်။

| အခြေခံ                 |  ကြာချိန် |  စီးဆင်းနှုန်း |
| -------------------- | ----: | ----: |
| UDP 64×1380 batch ပို့လက်ခံ | 352.0 | 239.3 |
| TCP loopback RTT 1380 B  |  37.2 |  70.8 |

#### စမ်းသပ်နည်း

GRO မျှဝေ path သည် 44 segment oversized packet ကို slice လုပ်ပြီးသာဖြစ်ကာ ကူးယူ path ကလည်း အလားတူဘိုက်အရေအတွက်ကို ကူးယူသည်။ page pool နှင့် heap path နှစ်ခုစလုံးတွင် 1380 ဘိုက် seal/open တစ်ကြိမ်စီ အပြီးသတ်သည်။ UDP baseline တွင် round တစ်ခုစီ၌ 1380 ဘိုက် datagram 64 ခု ပို့ပြီး အားလုံးကို ပြန်လည်လက်ခံသည်။ TCP baseline တွင် loopback connection ပေါ်၌ RTT တစ်ကြိမ် အပြီးသတ်သည်။ timer wheel တွင် session 1၊ 64၊ 1024 နှင့် 10000 တွင် upsert နှင့် expiry scan တစ်ခုစီကို အသီးသီး အကောင်အထည်ဖော်သည်။

#### ပြန်လည်အကောင်အထည်ဖော်

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
