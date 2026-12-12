### ဒီစက် loopback

loopback လမ်းကြောင်းတွင် ကွန်ရက် latency နှင့် packet loss မရှိသဖြင့် protocol၊ hash နှင့် disk overhead ကို လေ့လာရန်အတွက် အသုံးပြုသည်။ စမ်းသပ်စက်မှာ Apple M2 Max (12 core၊ 64 GiB)၊ macOS 27.0.1 ဖြစ်သည်။ `msync` ကို `serve` နှင့် `sync` သုံးပြီး ပေါက် 4 ခုဖြင့် UDP loopback အဖြစ် ဖြင့်ထားကာ `rsync 3.5.2` ဖြင့် ဒီစက်ပေါ်ရှိ ဒိုင်ရက်တိုရီကို ကူးယူသည်။ အုပ်စုတစ်ခုစီကို 5 ကြိမ် အလှည့်ကျဖြင့် ဖြင့်ထားကာ median ကို ယူသည်။ ကူးယူမှုမတိုင်မီနှင့် နောက်ပိုင်းတွင် SHA-256 အပြည့်အစုံကို verify ပြီး debug log ကို ပိတ်ထားသည်။

`rsync` incremental တွင် `--no-whole-file --modify-window=-1` ကို အသုံးပြုပြီး၊ ပုံမှန်အားဖြင့် second-level modify time ကြောင့် sub-second rewrite များကို မမြင်မိနိုင်ခြင်းမှ ရှောင်ရှားသည်။ `rsync` တွင် `--delete` ကို အသုံးပြုပြီး `msync` တွင် `--no-gitignore` ကို အသုံးပြုကာ `rsync` နှင့် ဒိုင်ရက်တိုရီအပြည့်အစုံကို ကိုက်ညီစေသည်။

အပြည့်အစုံ sync-

| အခြေအနေ           | ဖိုင်အရေအတွက် |   ဒေတာပမာဏ |   msync | rsync -a | အချိန်အချိုး |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| ဖိုင်တစ်ခုတည်း ပေါင်းစပ်အသုံးပြုမှု |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| ဖိုင်ငယ်များ         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Source repo       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Crate source       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Peak memory-

| အခြေအနေ           |   msync |   rsync |
| :------------- | ------: | ------: |
| ဖိုင်တစ်ခုတည်း ပေါင်းစပ်အသုံးပြုမှု | 568 MiB | 9.2 MiB |
| ဖိုင်ငယ်များ         |  26 MiB | 9.3 MiB |
| Source repo       |  74 MiB |  10 MiB |
| Crate source       |  85 MiB |  23 MiB |

Incremental sync၊ အကြီးဆုံးဖိုင်တွင်ရှိသော 4 KiB ကို ပြန်ရေးပြီး၊ single-file အခြေအနေတွင် ထပ်မံ 1 MiB ကို ပြန်ရေးသည်-

| အခြေအနေ           |        ပြောင်းလဲမှုပမာဏ |   msync | rsync -a | အချိန်အချိုး |
| :------------- | ------------: | ------: | -------: | -----: |
| ဖိုင်တစ်ခုတည်း ပေါင်းစပ်အသုံးပြုမှု | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Source repo       |         4 KiB |   78 ms |   129 ms |  1.65x |
| Crate source       |         4 KiB |   72 ms |   199 ms |  2.76x |

Single-file အပြည့်အစုံ sync အခြေအနေတွင် `msync` ၏ steady-state wire transfer ပမာဏသည် 539 MiB ခန့်ဖြစ်ပြီး `rsync` သည် မူလ 1153 MiB ကို ကူးယူသည်။ compressible ဖြစ်သော စာသားများကို zstd ဖြင့် compress ပြီးနောက် အလွန်သေးငယ်သွားပြီး၊ compressible မဟုတ်သော random segment များမှာမူ မူလအရွယ်အစားအတိုင်း ခန့်မှန်းစွာ ဆက်လက်တည်ရှိသည်။ Incremental အခြေအနေတွင် `msync` သည် 24 မှ 62 KiB အထိသာရှိသော chunk digest များနှင့် ပြောင်းလဲထားသော chunk များကို ပို့ဆောင်ပြီး၊ ကျန် chunk များကို ဒီစက်ပေါ်ရှိ ဖိုင်ဟောင်းမှ ပြန်လည်အသုံးပြုသည်။

loopback bandwidth မှာ လုံလောက်ပြီး latency သည် သုညနီးပါးဖြစ်သဖြင့် `rsync` ၏ ဒီစက် incremental rebuild သည် လုံလောက်စွာ လျင်မြန်သည်။ ထို့ကြောင့် single-file incremental တွင် `msync` သည် `rsync` ထက် နှေးကွေးသည်။ Public network လမ်းကြောင်း၏ incremental bottleneck မှာ round-trip latency ဖြစ်ပြီး ဒီစက် disk မဟုတ်ပါ။ ထိုအခြေအနေတွင် `msync` ၏ chunk-based transfer နှင့် local reuse တို့က ပိုမိုအားသာသည်—ရှေ့အပိုင်းရှိ actual public network ဒေတာကို ကြည့်ပါ။

`msync` ၏ peak memory သည် `rsync` ထက် မြင့်မားပြီး ၎င်းသည် `hio` ၏ receive page pool နှင့် `mpath` ၏ in-flight window တို့ကြောင့် ဖြစ်ပေါ်လာသည်။ လက်ရှိတွင် peak တန်ဖိုးအတိုင်း reserve ထားပြီး နောက်ပိုင်းတွင် path MTU နှင့် in-flight bytes အလိုက် လျှော့ချနိုင်သည်။

Reproduce-

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
