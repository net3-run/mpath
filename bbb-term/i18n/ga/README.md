# Meaisín stáit teirminéil, sioncrónú stáit agus réamh-mheas áitiúil

Is inneall teirminéil é `bbb-term` gan rith-am agus gan I/O seachtrach, comhdhéanta de pharsálaí VT500/xterm/OSC, d’algartam difríochta scáileáin, de phrótacal sioncrónaithe stáit (SSP) agus de réamh-mheas eochairí oiriúnaitheach, ag baint úsáide as [autozstd](https://crates.io/crates/autozstd) agus [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) chun ionchódú comhbhrúite a chur i gcrích.

Parsálann an freastalaí aschur an teirminéil go staid ghréille agus ní tharchuireann sé ach seatálacha difríochta scáileáin; is féidir leis an gcliant teacht le chéile ar phictiúr comhsheasmhach fós i líonraí ina mbíonn caillteanas paicéad, fánaíocht nó moill ard.

## Feidhmíocht

${ ./bench/overview.md }

## Úsáid agus Comhéadain

```rust
//! Taispeánann sé `SspHost`, sioncrónú blúiríní go `SspClient`, difríocht scáileáin agus réamh-mheas ionchuir áitiúil.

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

  // Cuireann an cliant eochairí i scuaine agus déanann sé macalla réamh-mheasa oiriúnaithigh láithreach i gciseal an scáileáin áitiúil
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Déanann an PTY cianda macalla ar charachtair agus pacáistíonn sé blúiríní de staid chomhbhrúite SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Déanann an cliant blúiríní stáit a athchóiriú agus réitíonn sé réamh-mheas áitiúil deimhnithe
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

  // Ionchódaíonn sé frámaí stáit incriminteacha, athsheinneann sé go háitiúil iad, agus ansin gineann sé seichimh rialaithe ANSI chun an teirminéal a athnuachan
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

### Parsáil Teirminéil agus Greille Scáileáin

- `VtParser::feed`: Scanann sé rannóga inphriontáilte as a chéile de chuid ASCII agus seichimh CSI / OSC / SGR / DECRQM / prótacal méarchláir Kitty / stíle cúrsóra `DECSCUSR` agus nuashonraíonn sé `Screen`; láimhseálann sé foireann carachtar táib DEC, mód iseachtála `IRM`, stadanna táib saincheaptha, clampáil theorann `CUU`/`CUD` laistigh de réigiún scrollaithe, chomh maith le módanna ar nós `?5` inbhéartú, `?1007` scrolladh malartach, `?1048` sábháil an chúrsóra.
- `Screen`: Coinníonn sé maoláin phríomhúla agus mhalartacha agus réigiúin scrollaithe; gabhann gach `Cell` 8 mbeart seasta, agus stóráiltear dathanna i `StyleTable` atá comhroinnte de réir an scáileáin; is thart ar 96 KiB é méid scáileáin 200×60.
- Braisleanna graiféime: Fanann comharthaí diacriticeacha teangmhálacha, nascóirí leithead-nialas `U+200D`, roghnóirí malairte `U+FE0F` agus bratacha réigiúnacha slán le linn parsála, difríochta agus rindreála ANSI, agus ní dháiltear cuimhne bhreise ar línte téacs lom.

### Difríochtaí Stáit agus Rindreáil Seichimh Teirminéil

- `encode_diff_to_vec` / `decode_apply_diff`: Ionchódú agus díchódú frámaí incriminteacha le haghaidh réimsí salacha ar leibhéal líne agus leideanna scrollaithe íosta.
- `render_ansi`: Scríobhann sé go díreach chuig `Vec<u8>`, agus ní dhéanann sé ach suíomh cúrsóra íosta, aistriú datha, scriosadh páirteach agus seichimh `REP` carachtar athchleachta a aschur; sioncrónaítear inbhéartú `DECSCNM` agus scrolladh malartach `?1007` leis an teirminéal seachtrach de réir mar a athraíonn na módanna.

### Prótacal Sioncrónaithe Stáit agus Réamh-mheas Ionchuir

- `SspHost` / `SspClient`: Soláthraíonn siad fuinneog chumasc 8 ms, blúiríní fráma agus aththarchur á chúlchéimniú de réir an ráta líne, teacht le chéile admhálacha agus sioncrónú mhéid an teirminéil; le linn aschur comhshioncronaithe `DEC 2026`, comhthiomsaítear an fráma iomlán, agus tar éis fráma a chailleadh, déantar é a athsheoladh go tosaíochta ón seatáil dhearbhaithe.
- `PredictionEngine`: Tacaíonn sé le ceithre mhód: `Adaptive`, `Always`, `Never` agus `Experimental`. Déanann ionsá agus cúlspás laistigh den líne an téacs tar éis an chúrsóra a aistriú ar fad ar dheis nó ar chlé; díghrádaíonn línte a bhfuil carachtair leathana nó braisleanna graiféime iontu go clúdach; úsáideann carachtair nua stíl na cille ar an taobh clé, agus scaiptear an fhíorstíl tar éis don fhreastalaí é a dheimhniú. Ní chuirtear ach an ghlúin réamh-mheasa sin agus glúnta níos déanaí ar neamhní de bharr mí-mheaitseála, agus ní dheimhnítear go deo i gcásanna gan mhacalla ar nós boscaí pasfhocail; ní mhúchtar an réamh-mheas sula ndéantar é a dheimhniú (histéiréis), agus cuirtear líne fhothu leis chun moill a chur in iúl nuair nach ndéantar é a dheimhniú le fada. Is féidir le `StatusBanner` barraí leide maidir le hathcheangal agus líonra lag a rindreáil.

## Sonraí Measúnaithe Feidhmíochta

${ ./bench/detail.md }
