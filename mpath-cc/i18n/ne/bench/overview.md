एकल मेशिन Criterion माइक्रो-बेन्चमार्क (Apple M2 Max (12 कोर, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`)। प्रत्येक नमुनाले एउटा ACK इनकुइउ, एउटा भेर्ज निर्णय र एउटा भेर्ज टाइमस्टम्प पूरा गर्दछ:

![mpath-cc प्रत्येक कन्जेससन मोडको एकल निर्णय समय](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

तालिकामा एकक `ns/op`, जति सानो उति राम्रो:

| मोड       |  औसत |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
