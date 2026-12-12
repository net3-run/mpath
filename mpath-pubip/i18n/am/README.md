# የድርብ-ስታክ የፀሐይ-ገጽ አድራሻዎች እና የአውታረ መረብ ቶፖሎጂ ማጣራት

`mpath-pubip` ለብዙ-መንገድ NAT ማለፍ አሲንክሮኒስ የድርብ-ስታክ የፀሐይ-ገጽ IPv4 / IPv6 ማጣራት፣ ከብዙ ምንጮች የሚመጡ የSTUN ተግባራትን መመደብ፣ የBitTorrent IPv6 Mainline DHT ቀዝቃዛ ማስጀመር እና በተለያዩ መድረኮች መካከል የተቋረጠ ግንኙነት እንደገና ለማገናኘት የሚያስችል ማክሰካሽ ያቀርባል።

የፊዚካዊ የአውታረ መረብ ገጽ አድራሻዎችን፣ የኦቨርሌይ አውታረ መረብ ምናባዊ አድራሻዎችን እና የአካባቢያዊ አውታረ መረብ የግል አድራሻዎችን ይለያያል፤ የፀሐይ-ገጽ ማግኘት በተለያዩ ASN ያላቸው አቅራቢዎች በሕጋዊ ቁጥር የሚደረግ የጋራ ውሳኔ ድምፅ አማካይነት ስለሚከናወን፣ አንድ ኖድ እንዳያስመስል ይከላከላል፤ የኦቨርሌይ አውታረ መረቡ Tailscale / WireGuard / ZeroTierን በራሱ ይለይና `docker`፣ `clash` እና `198.18.0.0/15`ን ይገድባል።

## አጠቃቀም እና መገናኛዎች

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // የፀሐይ-ገጽ አድራሻዎችን እና የስርዓት አውታረ መረብ ለውጦችን የሚከታተል የጀርባ ማክሰካሽ ያስጀምራል
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // የመጀመሪያውን የድርብ-ስታክ STUN እና BT DHT ማጣራት ሕጋዊ ቁጥር ያለው የጋራ ውሳኔ እስኪደርስ ይጠብቃል
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

በ`hio` የክስተት ዑደት ውስጥ የሚሠራ የድርብ-ስታክ ማጣራት እና ሕያውነት ማስጠበቂያ ማክሰካሽ፦

- IPv4 እና IPv6 በየራሳቸው በአንድ ጊዜ ይፈተናሉ፤ አንዱ ስታክ ያልተገኘ ሲሆን ሌላውን አይከለክልም፤
- በEWMA RTT እና በኤክስፖነንሻል ማቀዝቀዣ ላይ የተመሠረተ የተቃራኒ ፉክክር መሣሪያ፣ አቅራቢዎችን በቡድን ድምፅ ይሰጣል (`ConsensusTally`)፤
- `PlatformNetMonitor`ን ያካትታል (በLinux `AF_NETLINK`፣ በmacOS `PF_ROUTE` እና በተለያዩ መድረኮች ላይ ወደ ፖሊንግ የሚመለስ ማገገሚያ)፤ የአውታረ መረብ ገጽ ወይም የመንገድ ለውጥ ከተከሰተ በኋላ በዲባውንስ ጊዜ ክፍተት በኩል ዳግም ያዘምናል።

### `DhtProber` እና የምስል ቀዝቃዛ ማስጀመር

[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) አማካይነት በአሊባባ፣ ቲንሰንት እና ሌሎች DoH አገልጋዮች ላይ የBitTorrent የሥር ኖድ AAAA ሪኮርዶችን በቅድሚያ ይፈልጋል፣ እንዲሁም `"want": ["n4", "n6"]` ያካተተ BEP 32 / BEP 42 ጥያቄ ይልካል፤ በአስፈላጊነት የTsinghua TUNA እና የUSTC ምስሎችን Ubuntu ይዞ ያለውን ይፋዊ `.torrent` ያውላል፣ በIPv6 Tracker እና በBT `PORT` መልእክት አማካይነትም የአገር ውስጥ ዝግ የሆነ DHT አውታረ መረብን ቀዝቃዛ ያስጀምራል።

### የስኔሽን ማንበብ እና በኮር መካከል ማቅዳት

`current` ለእያንዳንዱ ቴራድ የተለየ፣ ዜሮ አላሎኬሽን ያለውን የቅርብ ጊዜ ስኔሽን ለማንበብ ያስችላል።

`replica_channel()` የSPSC መተላለፊያ ይፈጥራል፤ `add_replica_tx(tx)` የላኪውን ወደ ማክሰካሹ ያያዛል እና የአሁኑን ስኔሽን ወዲያውኑ አንድ ቅጂ ይልካል። `spawn_replica_listener(rx)` በሰራተኛ ኮር ላይ የምስል ማክሰካሽን ያስጀምራል፤ የፀሐይ-ገጽ መጨረሻዎችን ለማጋራት የሚወዳደሩ መቆለፊያዎችን ወይም አቶሚክ ተለዋዋጮችን አያስፈልግም።

`trigger_refresh()` ጀርባው ወዲያውኑ አንድ ማጣራት እንዲጀምር ይጠይቃል።

## የባህሪያት መቼት

በነባሪ ከባድ ጥገኝነቶች አይቀላቀሉም፤ ስለዚህ `bbb` እና ዋናው `msync` ብዛታቸውን ከTLS ነፃ ሆነው ይቆያሉ፦

- `doh`፦ RFC 8484 DoH ትርጓሜ፣ [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) እና የ`hio`ን TLS/ጥያቄ ስታክ ያስገባል፤
- `dht`፦ የBitTorrent Mainline DHT ኢንኮዲንግ እና ዲኮዲንግ፤ `doh` ጋር ተደምሮ በመስመር ላይ ማጣራት ይችላል፤
- `mirror`፦ የIPv6 DHT ምስል ቀዝቃዛ ማስጀመር፤ `doh` እና `dht`ን በውስጥ ያካትታል፤
- `netmon`፦ በLinux `AF_NETLINK` / macOS `PF_ROUTE` ላይ የተመሠረተ የአውታረ መረብ ክስተት ማክሰካሽ፤ ሲያልቀላቀል ወደ ፖሊንግ ይመለሳል፤
- `full`፦ ከላይ ያሉትን ሁሉ ያካትታል።

የSTUN ሪፍሌክሽን፣ የአካባቢያዊ የአውታረ መረብ ገጽ ማጥራት፣ የጋራ ውሳኔ ድምፅ እና የቅንብር ዓይነቶች ሁልጊዜ ይገኛሉ።
