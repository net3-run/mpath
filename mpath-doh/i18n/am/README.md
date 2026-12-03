# የብዙ ምንጭ DoH ሪኩርሲቭ ምናጃ

`mpath-doh` በ [hio](https://atomgit.com/net3/hio) የአንድ-ኮር ሙሉ-ጊዜ አሲንክሮነስ ጊዜ ገጽ ላይ ሆኖ RFC 8484 DoH ምናጃን ይፈጥራል። በመጀመሪያ ህዝባዊ (ኣሊ፣ ትሰንት፣ 360) እና ዓለማዊ (Cloudflare፣ Google፣ Quad9) የቅርጭ ምንጮች ቅድመ-ፎቅ IP በውስጥ ገብቶ፣ ግልጽ DNS ሳይጠይቅ በተመሳሳይ ጊዜ ውድ ምናጃ ያደርጋል።

በውስጥ ግራ-ኩቅ ኢንቴግሬቴድ ማመልከቻ፣ TTL ወሰን-ሆኖ ካሽ እና ሙከራ ማጣሪያ በመጠቀም አገናኝነት እና ቅልጥፍት ይጠብቃል፤ ሙሉው ሂደት `Arc`፣ ቁልፎች ወይም አቶሚክ ስራዎች አይጠቀምም።

## መጠቀም እና ገባዝ

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // የብዙ ምንጭ ውድ ምናጃ በመፍጠር፣ ህዝባዊ እና ዓለማዊ DoH ኖድ ጠቅላይድ IP በውስጥ ገብቶ
    let resolver = DohResolver::new(DohCfg::default());
    // AAAA እና A ቅጂት በተመሳሳይ ጊዜ ሲገናዘብ፣ ሙከራ ወይም ወጻ ግሎባል አድራሻዎች በራስ-ሰር ይጠጋሉ
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### ምናጃ መፍጠር

`DohResolver::new` ከ `DohCfg` ጋር የሰነሰል-ባብ ምናጃ ይፈጥራል። ሁለትም ላይኛው ገቢ ለራሱ bootstrap IP የተፈቀደ ዝርዝር የተከፋፈለ ነው፤ በመጀመሪያ ህዝባዊ ኖዶች ቀዳሚነት ይሰጣሉ፣ ከብዙ አገልጋኝ ቡድኖች ጋር ይተካሉ።

### የምናጃ ዘዴዎች

`resolve_a`፣ `resolve_aaaa`፣ `resolve_txt` እና `resolve_dual` ሁሉም በተመሳሳይ-ጊዜ ግራ-ኩቅ ዘዴ ይጫወቃሉ። `NxDomain` ከተገኘ ጊዜ ገዢ ነጻ መልስ ትርጉም ይቆጥባል፤ `resolve_dual` በአንድ ጊዜ AAAA እና A ጥያቄዎችን ይልካል፣ ሁለት-ክፍል ግንባታ ክፋይ መጀመሪያ አግባሽ ጊዜን ይቀንሳል።

### መልስ ማጣሪያ

`is_sane_dns_ip` መልስ አድራሻዎች ዓለማዊ-ማስቀዳቂ ግሎባል ገባዝ ወሰን ውስጥ መኖራቸውን ያረጋግጣል፤ ግላዊ ኔትወርክ ክፍሎች፣ CGNAT (`100.64.0.0/10`)፣ Fake-IP፣ Teredo እና የተለመዱ DNS ሙከራ ቆንጆዎችን ይከላከላል።
