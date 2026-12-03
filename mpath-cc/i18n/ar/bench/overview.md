مقياس micro-benchmark لجهاز واحد باستخدام Criterion (Apple M2 Max (12 نواة، 64 GiB)، macOS arm64، `rustc 1.102.0-nightly`). تنجز كل عينة إدراج ACK واحد، وقرار إرسال واحد، وختم وقت إرسال:

![زمن القرار الفردي لكل نمط ازدحام في mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

وحدة الجدول: `ns/op`، والأقل أفضل:

| نمط       | المتوسط |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |
