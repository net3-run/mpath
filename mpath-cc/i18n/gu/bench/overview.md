સિંગલ-મશીન Criterion માઇક્રોબેન્ચમાર્ક (Apple M2 Max (12 કોર, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). દરેક નમૂનામાં એક ACK એનક્યૂ, એક મોકલણીનો નિર્ણય અને એક મોકલણીની ટાઇમસ્ટેમ્પ નોંધવાની ક્રિયા પૂર્ણ થાય છે:

![mpath-cc ના વિવિધ કંજેશન મોડમાં એક નિર્ણય માટે લાગતો સમય](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

કોષ્ટકમાં એકમ `ns/op` છે, જેટલું ઓછું એટલું સારું:

| મોડ       | સરેરાશ |
| --------- | ---: |
| Highspeed |   83.1 |
| Smooth    |   54.5 |
| Balanced  |   45.2 |
