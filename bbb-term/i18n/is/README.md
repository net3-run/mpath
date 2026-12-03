# Terminalstöðuvél, stöðusamstilling og staðbundin spágát

`bbb-term` er terminalvél með núll keyrslutíma og án ytri I/O, samsett úr VT500/xterm/OSC þátturum, skjámunaralgrími, stöðusamstillingarsamskiptareglu (SSP) og aðlögunarhæfri lyklaspágát, og notar [autozstd](https://crates.io/crates/autozstd) og [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) til að framkvæma þjöppunarkóðun.

Þjónninn þáttar terminalúttak í grindarstöðu og sendir aðeins skjámunarskyndimyndir; biðlarinn getur engu að síður náð samræmi í myndinni í netum með pakkatapi, reiki eða mikilli seinkun.

## Afköst

${ ./bench/overview.md }

## Notkun og viðmót

```rust
//! Sýnir `SspHost`, samstillingu brota við `SspClient`, skjámun og staðbundna inntaksspágát.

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

  // Biðlarinn raðar lyklum og birtir strax aðlögunarhæfa spágátarendurómun í staðbundnu myndlagi.
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Fjarlægt PTY endurómar stafi og pakkar SSP-þjöppuðum stöðubrotum.
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Biðlarinn setur stöðubrot saman aftur og samræmir staðfestar staðbundnar spágátir.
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

  // Kóðar aukningarstöðuramma og spilar þá aftur á staðnum, og myndar síðan ANSI-stýrisekvensur til að endurteikna terminalinn.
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

### Terminalþáttun og skjágrind

- `VtParser::feed`: skannar samfellda prentanlega ASCII-búta og CSI / OSC / SGR / DECRQM / Kitty-lyklaborðssamskiptareglur / `DECSCUSR`-bendilsstílsekvensur og uppfærir `Screen`; meðhöndlar DEC-tabstafasett, `IRM` innsetningaham, sérsniðin tabstopp, jaðarklemmingu `CUU`/`CUD` innan skrunsvæðis, auk `?5` andhverfrar skjámyndar, `?1007` skiptiskrunar og `?1048` vistunar bendils.
- `Screen`: heldur aðal- og varabuffum og skrunsvæði við; hver `Cell` er alltaf 8 bæti, litir eru geymdir í `StyleTable` sem er deilt á hverjum skjá, 200×60 skjár er um það bil 96 KiB.
- Grafemaþyrpingar: samsett hljóðtákn, `U+200D` núllbreiður tengill, `U+FE0F` afbrigðisvalur og svæðisflögg haldast heil í þáttun, mismun og ANSI-renderingu; hreinar textalínur úthluta engu aukaminni.

### Stöðumunur og terminalsekvensuteikning

- `encode_diff_to_vec` / `decode_apply_diff`: kóðun og afkóðun aukningarramma fyrir óhrein línusvæði og lágmarksskrunvísbendingar.
- `render_ansi`: skrifar beint í `Vec<u8>` og gefur aðeins út lágmarksstaðsetningu bendils, litaskipti, staðbundna hreinsun og `REP`-sekvensur endurtekinna stafa; `DECSCNM` andhverf skjámynd og `?1007` skiptiskrun samstillast við ytra terminal þegar hamir breytast.

### Stöðusamstillingarsamskiptaregla og inntaksspágát

- `SspHost` / `SspClient`: bjóða upp á 8 ms sameiningarglugga, rammabrot með endursendingu og afturhvarfi miðað við línuhraða, staðfestingarsamræmingu og samstillingu terminalstærðar; meðan samstillt úttak (`DEC 2026`) stendur yfir safna þeir heilum römmum saman, og eftir rammatap endursenda þeir með forgangi frá staðfestri skyndimynd.
- `PredictionEngine`: styður fjóra hamir: `Adaptive`, `Always`, `Never` og `Experimental`. Innsetning í línu og bakkstafur færa textann fyrir aftan bendilinn í heild sinni til hægri eða vinstri; línur með breiðum stöfum og grafemaþyrpingum lækka niður í yfirskriftarham. Nýjir stafir taka stíl reitsins vinstra megin, og raunverulegur stíll berst fyrst eftir staðfestingu þjónsins. Ósamræmi ógildir aðeins þá spágátarkynslóð og síðari kynslóðir; aðstæður án endurómunar, svo sem lykilorðareitir, eru aldrei staðfestar; spágát er ekki slökkt fyrir staðfestingu (hysteresis), og ef staðfesting hefur lengi frestast er töf tilgreind með undirstrikun. `StatusBanner` getur birt tilkynningastikur um endurtengingu og lélegt net.

## Sundurliðun afkastamælinga

${ ./bench/detail.md }
