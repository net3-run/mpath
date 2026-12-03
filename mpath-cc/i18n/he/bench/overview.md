בדיקת מיקרו Criterion במכונה יחידה (Apple M2 Max (12 ליבות, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`)). כל דוגמה מבצעת הצבת ACK לתור, החלטת שליחה וחותמת זמן שליחה:

![זמן החלטת שליחה בודדת בכל מצב עיבוי ב-mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

יחידות בטבלה `ns/op`, ככל שהנמוך יותר כך טוב יותר:

| מצב       | ממוצע |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |
