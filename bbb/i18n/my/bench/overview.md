9 ကွန်ယက်ကွဲလဲသော စစ်တကယ်စက်များပေါ်မူတည် (တစ်လုံးတည်း စက်၊ တစ်လုံးတည်း အမြန်နှုန်း၊ သေချာသော `parity` စစ်ဆေးမှု ဖြတ်သန်းပြီး) geometric mean နှိုင်းယှဉ် ရလဒ်:

![bbb obfuscation မြန်ဆန်မှုနှင့် မကြီးစက်များ စစ်တကယ်စက် လုပ်ဆောင်ချက် နှိုင်းယှဉ်](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

throughput ယူနစ်မှာ `MiB/s` ဖြစ်ပြီး၊ round-trip encode/decode latency ယူနစ်မှာ `ns/op` ဖြစ်သည်:

| ပayload bytes | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | အမြန်နှုန်း |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64         |             1454.0 |               146.8 |            42.0 |            415.7 |         9.90x |
| 512        |             4663.7 |               199.9 |           104.7 |           2442.4 |        23.33x |
| 1400       |             5030.4 |               203.2 |           265.4 |           6569.1 |        24.75x |

terminal state machine နှင့် shared port multiplexing ပေါင်းစုံ (geometric mean):

| metric                                      |     တိုင်းတာသော ပျမ်းမျှ |
| ------------------------------- | -----------------------: |
| `bbb-term` VT parse (200x60)                |              144.4 MiB/s |
| `bbb-term` စက်ရံ ကွဲပြားမှု / ANSI ပြသခြင်း |        86.9 us / 63.1 us |
| `bbb-term` ကီး ခန့်မှန်း တုံ့ပြန်မှု         |               11.6 ns/op |
| `HioMpMux` 4 ဆီးရှင် မျှဝေ port forwarding   | 31.4 Kpps (31.81 us/pkt) |
| loopback key RTT (P50 / P95)                |           31.2 / 67.2 us |
| UDP port ပြောင်းလဲ handover နောက်ကျမှု          |                 260.9 us |
