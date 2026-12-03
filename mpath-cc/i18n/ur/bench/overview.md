ایک مشین پر Criterion مائیکرو بینچ مارک（Apple M2 Max（12 کورز، 64 GiB），macOS arm64، `rustc 1.102.0-nightly`）。 ہر نمونہ ایک ACK انکویو، ایک بھیجنے کا فیصلہ اور ایک بھیجنے کا ٹائم اسٹیمپ مکمل کرتا ہے:

![mpath-cc میں ہر کنگسٹن موڈ کے ایک فیصلے میں لگنے والا وقت](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

جدول میں اکائی `ns/op` ہے، کمترہ بہتر:

| موڈ       | اوسط |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
