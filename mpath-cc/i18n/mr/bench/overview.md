एकल-मशीनवर Criterion सूक्ष्म-बेन्चमार्क (Apple M2 Max (12 कोअर, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). प्रत्येक नमुन्यामध्ये एक ACK क्यूपीकॅराईज, एक पाठवणी निर्णय आणि एक पाठवणी टाइमस्टॅम्प पूर्ण होतो:

![mpath-cc प्रत्येक कॉन्जेशन मोडसाठी एकदात्मक निर्णय विलंब](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

तक्त्यातील एकक `ns/op`, किंमत जितकी कमी तितकी चांगली:

| मोड       | सरासरी |
| --------- | ---: |
| Highspeed |   83.1 |
| Smooth    |   54.5 |
| Balanced  |   45.2 |
