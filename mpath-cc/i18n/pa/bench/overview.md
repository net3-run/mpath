ਏਕ ਮਸ਼ੀਨ Criterion ਮਾਈਕ੍ਰੋ-ਬੈਂਚਮਾਰਕ (Apple M2 Max (12 ਕੋਰ, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`)। ਹਰ ਸੈਂਪਲ ਵਿੱਚ ਇੱਕ ACK ਕਿਊ-ਦਾਖਲੀ, ਇੱਕ ਭੇਜਣ-ਫੈਸਲਾ ਅਤੇ ਇੱਕ ਭੇਜਣ-ਟਾਈਮਸਟੈਂਪ ਪੂਰੇ ਹੁੰਦੇ ਹਨ:

![mpath-cc ਦੇ ਹਰ ਕੰਜੈਸ਼ਨ ਮੋਡ ਦਾ ਇੱਕ-ਵਾਰੀ ਫੈਸਲਾ-ਸਮਾਂ](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

ਟੇਬਲ ਵਿੱਚ ਇਕਾਈ `ns/op`, ਘੱਟਾ ਚੰਗਾ:

| ਮੋਡ       |  ਔਸਤ |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
