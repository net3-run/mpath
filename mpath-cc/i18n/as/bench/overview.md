একক মেশিন Criterion সূক্ষ্ম ব্যাংচমাৰ্ক (Apple M2 Max (12 কোৰ, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`)। প্ৰতিটো নমুনাত এটা ACK কুইংত সোমোৱা, এটা প্ৰেৰণা সিদ্ধান্ত আৰু এটা প্ৰেৰণা টাইমষ্ট্যাম্প সম্পূৰ্ণ হয়:

![mpath-cc ৰ প্ৰতিটো কনজেষ্টন মোডত একবাৰৰ সিদ্ধান্ত সময়](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

তালিকাত একক `ns/op`, যিমান কম সেমান ভাল:

| মোড       |  গড় |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
