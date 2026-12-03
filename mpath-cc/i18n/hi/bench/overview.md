स्टैंडअलोन Criterion माइक्रोबेंचमार्क（Apple M2 Max（12 कोर, 64 GiB）, macOS arm64, `rustc 1.102.0-nightly`）। प्रत्येक सैंपल एक ACK कतार में जोड़ना, एक ट्रांसमिशन निर्णय और एक ट्रांसमिशन टाइमस्टैम्प पूर्ण करता है:

![mpath-cc के सभी कंसेशन मोड में एकल निर्णय का समय](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

तालिका में इकाई `ns/op`, जितनी कम उतनी बेहतर:

| मोड       |  औसत |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
