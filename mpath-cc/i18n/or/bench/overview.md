ଏକକ ମାଶିନ୍ Criterion ମାଇକ୍ରୋବେନ୍ଚମାର୍କ (Apple M2 Max (12 କୋର୍, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`)। ପ୍ରତ୍ୟେକ ନମୁନାରେ ଏକ ACK କ୍ୟୁଅଲ୍, ଏକ ପ୍ରେରଣ ନିଷ୍ପତ୍ତି ଏବଂ ଏକ ପ୍ରେରଣ ସମୟମୁହୂର୍ତ୍ତା ସମ୍ପୂର୍ଣ୍ଣ ହୁଏ:

![mpath-cc ପ୍ରତ୍ୟେକ କଂଜେସ୍ଟନ୍ ମୋଡ୍‌ରେ ଏକକ ନିଷ୍ପତ୍ତି ସମୟ](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

ସାରଣୀରେ ଏକକ `ns/op`, କମ୍ ହେଲେ ଭଲ:

| ମୋଡ୍      | ହାରାହାରି |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |
