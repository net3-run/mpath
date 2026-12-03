একক-মেশিন Criterion মাইক্রোবেঞ্চমার্ক (Apple M2 Max (12 কোর, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`)। প্রতিটি স্যাম্পলে একটি ACK কিউয়িং, একটি পাঠানোর সিদ্ধান্ত এবং একটি পাঠানোর টাইমস্ট্যাম্প সম্পন্ন হয়:

![mpath-cc-এর প্রতিটি কংজেশন মোডের একক সিদ্ধান্তের সময়](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

টেবিলের একক `ns/op`, যত কম তত ভালো:

| মোড       | গড় মান |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |
