තනි-මැෂින් Criterion මයික්‍රෝ-බෙන්ච්මාර්කය (Apple M2 Max (කෝර් 12, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). එකම බෆරයක seal+open ආපසු-යාම:

![mpath-obfs විවිධ ඇල්ගොරිතමවල පණිවිඩ දිග අනුව ප්‍රවාහය](https://x-0.kdns.fr/toIMjfC8eQyrdEw9IETTUrpUdtRg9T7GvhvwsTf7MTU)

සටහනේ ඒකකය `MiB/s` වන අතර, වැඩි වන තරමට හොඳය:

| ඇල්ගොරිතමය              |   64 B |  512 B |  1400 B |
| ----------------- | -----: | -----: | ------: |
| ihash obfs        | 3487.5 | 9627.7 | 11735.4 |
| AES-128-GCM       | 1028.7 | 2124.0 |  2117.4 |
| obfs + AEAD-128   |  934.1 | 1997.9 |  2041.6 |
| obfs + AEGIS-128L |  525.3 | 2853.8 |  4488.5 |
