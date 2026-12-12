سنگل مشین Criterion مائیکرو بینچ مارک (Apple M2 Max (12 کور، 64 GiB)، macOS arm64، `rustc 1.102.0-nightly`)۔ اسی بفر پر seal+open کا رفت و برگشت:

![mpath-obfs کے ہر الگورتھم کا پیکیج لمبائی کے لحاظ سے تھروپٹ](https://x-0.kdns.fr/toIMjfC8eQyrdEw9IETTUrpUdtRg9T7GvhvwsTf7MTU)

جدول میں اکائی `MiB/s` ہے، جتنی زیادہ ہو اتنی بہتر:

| الگورتھم              |   64 B |  512 B |  1400 B |
| ----------------- | -----: | -----: | ------: |
| ihash obfs        | 3487.5 | 9627.7 | 11735.4 |
| AES-128-GCM       | 1028.7 | 2124.0 |  2117.4 |
| obfs + AEAD-128   |  934.1 | 1997.9 |  2041.6 |
| obfs + AEGIS-128L |  525.3 | 2853.8 |  4488.5 |
