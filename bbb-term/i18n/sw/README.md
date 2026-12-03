# Mashine ya Hali ya Kitufe, Usawazishaji wa Hali na Utabiri wa Ndani

`bbb-term` ni injini ya kitufe isiyo na ugavi wa utendaji na isiyo na I/O ya nje, inayoundwa na viambaji vya VT500/xterm/OSC, algoritimu ya tofauti za skrini, msimamo wa usawazishaji hali (SSP) na utabiri wa kifurushi kinachojijadili, na inatumia [autozstd](https://crates.io/crates/autozstd) na [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) kumaliza uchafuzi na uchaji.

Hudhurisha huichamua toleo la kitufe kuwa hali ya gridi, husafirisha picha-tovuti za tofauti za skrini pekee, mteja anaweza bado kufikia taswira iliyosawazishwa ingawa katika mtandao unaopoteza vitufe, uhamisho au ucheleweshaji wa juu.

## Ufanisi

${ ./bench/overview.md }

## Matumizi na Kiingilio

```rust
//! Inaonyesha `SspHost`, usawazishaji wa vipande kwa `SspClient`, tofauti za skrini na utabiri wa kuingiza ndani.

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // Mteja anaweka vihurusho kwenye mistari, na mara moja kufanya utabiri wa kujijadili wa kutoa kinyume kwenye tabaka la taswira ndani
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // PTY ya mbali inatoa kinyume cha herufi, inachujikita vipande vya hali vilivyo na uchafuzi wa SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Mteja anachanua vipande vya hali, na kufikia utabiri wa ndani uthibitishwa
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // Kuchora fremu za hali za ongezeko na kucheza ndani, kisha kutengeneza mfululuo wa udhibiti wa ANSI ili kuweka upya kitufe
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### Uchambuzi wa Kitufe na Gridi ya Skrini

- `VtParser::feed`: Inatafutia sehemu za nanda ya ASCII zinazoelekezwa na mfululuo wa CSI / OSC / SGR / DECRQM / Kitufe cha Kitty / `DECSCUSR` wa mtindo wa kurasa na kuweka upya `Screen`; inashughulikia seti ya herufi za DEC, hali ya kuongeza `IRM`, nafasi za kupanga zinazofafanuliwa, kuvuja mipaka ya `CUU`/`CUD` ndani ya eneo la mzunguko, na hali kama `?5` kutoa kinyume, `?1007` skrini ya kubadilika, `?1048` uhifadhi wa kurasa n.k.
- `Screen`: Inahifadhi buffer kuu na ya mbadala pamoja na eneo la mzunguko; kila seli `Cell` ina baiti 8 bila kubadilika, rangi zimehifadhiwa kwenye `StyleTable` ya pamoja ya skrini, skrini ya 200×60 ni takribani KiB 96.
- Klasi za herufi: maudhui ya kugawanyika ya maneno, `U+200D` muunganisho wa unene sifuri, `U+FE0F` chaguo la aina tofauti na bendera za eneo vinabaki kamili wakati wa uchambuzi, kiasi cha tofauti na usanifu wa ANSI; mstari wa maandishi safi hauagizi hifadhi ya ziada.

### Tofauti za Hali na Usanifu wa Mfululuo wa Kitufe

- `encode_diff_to_vec` / `decode_apply_diff`: Uchaji na ukwibaji wa fremu za ongezeko za sehemu zilizo na matatizo ya mstari na ishara ndogo za mzunguko.
- `render_ansi`: Inandika moja kwa moja kwenye `Vec<u8>`, hutoa tu nafasi ndogo ya kurasa, kubadilisha rangi, kuchuja sehemu na mfululuo wa herufi rufu `REP`; `DECSCNM` kutoa kinyume na `?1007` skrini ya kubadilika hujisawazisha na kitufe la nje wakati hali inabadilika.

### Msimamo wa Usawazishaji Hali na Utabiri wa Kuingiza

- `SspHost` / `SspClient`: Hutolea dirisha la kuunganisha la ms 8, vipande vya fremu vinavyotumia kasi ya mstari kurejea na kutuma upya, uthibitisho wa ufanisi na usawazishaji wa ukubwa wa kitufe; wakati wa toleo la usawazishaji la `DEC 2026`, fremi nzima hujikusanya, baada ya fremi kutowepo hutumwa upya kwanza kutoka kwenye picha-tovuti iliyothibitishwa.
- `PredictionEngine`: Hutegea hali nne: `Adaptive`, `Always`, `Never` na `Experimental`. Kuongeza mstari na kufuta herufi hushindua maandishi baada ya kurasa kulia au kushoto kikamilifu, mistari yenye herufi zenye unene na klasi za herufi inabadilika kuwa kufichua; herufi mpya hubadilisha mtindo wa seli ya kushoto, hudhurisha huithibitisha kisha husambaza mtindo halisi. Kutosawazishana kunainua utabiri wa kizazi hicho na viliyofuatilia pekee; sanamu ya nenosiri na mazingira mengine yasiyo na kutoa kinyume hayathibitishi kamili; utabiri hauzamani kabla ya uthib

## Maelezo ya Upimaji wa Ufanisi

${ ./bench/detail.md }
