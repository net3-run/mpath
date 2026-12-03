# Réiteach athchúrsach DoH ó fhoinsí iolracha

Cuireann `mpath-doh` réiteoir DoH RFC 8484 i bhfeidhm, bunaithe ar rith-am asincrónach aonchroí [hio](https://atomgit.com/net3/hio) atá bunaithe ar chríochnú. Ó thús, tá seoltaí IP tosaithe ionsuite ann do nóid chriptithe intíre (Ali, Tencent, 360) agus idirnáisiúnta (Cloudflare, Google, Quad9), rud a fhágann nach bhfuil DNS i dtéacs soiléir ag teastáil chun réiteach rásúil comhthreomhar a dhéanamh.

Go hinmheánach, úsáidtear sceidealú fálaithe oiriúnaitheach, taisce atá teoranta de réir TTL agus scagadh nimhiúcháin chun infhaighteacht agus moill íseal a chinntiú. Ní úsáidtear `Arc`, glasanna ná oibríochtaí adamhacha in aon chuid den phíblíne.

## Úsáid agus comhéadain

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Cruthaigh réiteoir rásúil ilfhoinseach, le seoltaí IP statacha ionsuite do nóid DoH intíre agus idirnáisiúnta
    let resolver = DohResolver::new(DohCfg::default());
    // Réitigh taifid AAAA agus A go comhthreomhar, agus scag seoltaí nimhiúcháin nó neamhphóiblí go huathoibríoch
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Réiteoir a chruthú

Cruthaíonn `DohResolver::new` réiteoir atá áitiúil don snáithe de réir `DohCfg`. Ceanglaítear liosta ceadaithe neamhspleách de sheoltaí IP tosaithe le gach sruth uachtarach. Tá tosaíocht ag na nóid intíre de réir réamhshocraithe, agus déantar iad a ghrúpáil agus a scaipeadh thar sholáthróirí éagsúla líonra.

### Modhanna réitigh

Úsáideann `resolve_a`, `resolve_aaaa`, `resolve_txt` agus `resolve_dual` go léir rásaíocht chomhthreomhar fálaithe. Nuair a fhaightear `NxDomain`, coimeádtar séimeantach an fhreagra dhiúltaigh údarásaigh. Seolann `resolve_dual` iarratais AAAA agus A ag an am céanna, rud a laghdaíonn moill bhunaithe an chéad cheangail dé-stac.

### Freagraí a scagadh

Fíoraíonn `is_sane_dns_ip` an bhfuil seoladh an fhreagra i raon poiblí atá inródaithe go domhanda. Cuireann sé cosc ar raonta príobháideacha, ar CGNAT (`100.64.0.0/10`), ar Fake-IP, ar Teredo agus ar sheoltaí IP coitianta a úsáidtear mar phoill dhubha chun DNS a nimhiú.
