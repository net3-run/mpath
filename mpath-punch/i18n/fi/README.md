# Ajonaikariippumaton NAT-rei'ityscoordinoiminen

`mpath-punch` vastaa kahden reitin avaamisesta NAT:n taakse: se vaihtaa osapuolten NAT-tyypit ja ehdokasosoitteet, valitsee suoran, kartiomaisen, symmetrisen tai välityspohjaisen strategian sekä luovuttaa onnistuneen kartoituksen jälkeen suoraan istunnolle toimitettavan linkin. Kun UDP ei ole käytettävissä, yhteyden voi avata samanaikaisesti myös TCP:llä.

Crate ei itse koske soketteja tai kelloa. Kaikki I/O ohjataan `PunchHost`-rajapinnan kautta ja kaikki signaalit syötetään `PunchSignal`-rajapinnan kautta, joten sama strategiakokonaisuus voi toimia sekä todellisessa `hio`-ajonaikaisessa [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) -osiossa että deterministisessä simulaattorissa [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Käyttö ja rajapinnat

```rust
//! Esittelee rei'itysstrategian valinnan osapuolten NAT-tyyppien perusteella sekä tarkistaa rei'ityksen kartoitusviestit.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Kartiomainen
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Tutkapaketti on kiinteästi 32 tavua ja sisältää magic-arvon sekä CRC32-tarkistuksen
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Vastapuoli vastaa Pong-viestillä omalla nonce-arvollaan
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Koko koodi on nähtävissä osoitteessa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Strategian valinta

`select_punch_method(local, remote)` kääntää molempien osapuolten `NatType`-arvot `UdpNatClass`-luokiksi (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) ja hakee niiden perusteella päätöstaulusta `PunchMethod`-arvon:

- `Direct`: Molemmat osapuolet ovat julkisella verkolla, joten yhteys muodostetaan suoraan.
- `Cone`: Jompikumpi osapuoli on avoin tai molemmat ovat kartiomaisia.
- `SymToCone`: Kartiomaisen ja symmetrisen NAT:n yhdistelmä.
- `BothEasySym`: Molemmat osapuolet käyttävät symmetristä NAT:ta, jonka vaiheaskel on ennakoitavissa.
- `TcpSimOpen`: Sovellus valitsee erikseen `TcpPuncher`-toteutuksen, kun UDP-reitti ei ole käytettävissä. Päätöstaulu ei palauta tätä arvoa.
- `RelayOnly`: Jompikumpi osapuoli on tuntematon tai käyttää kovaa symmetristä NAT:ta, joten yhteys voidaan muodostaa ainoastaan välityspalvelimen kautta.

### `PunchProfile` ja ehdokasosoitteet

`PunchProfile` sisältää `nat`-arvon, ennusteen vaiheaskelen `stride`, ristiriitojen ratkaisemiseen käytettävän `nonce`-arvon sekä enintään `MAX_CANDIDATE_CNT` kappaletta `Candidate`-kohteita. `Candidate` koostuu osoitteesta `LinkAddr`, prioriteetista sekä siitä, onko kyseessä reflektio-osoite. Toteutukset `Encode` / `Decode` mahdollistavat sen sijoittamisen suoraan hallintaviestin hyötykuormaan.

### `PunchPacket`

Kiinteän 32 tavun tutkapaketin magic- ja versiotietojen jälkeen tulevat järjestyksessä `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` ja `seq`. Paketin lopussa on 4 tavua CRC32-tarkistusta varten.

- `ping(session_token, sender_nonce, seq)` luo tutkapaketin.
- `pong(local_nonce)` luo vastausviestin.
- `encode_to(buf)` kirjoittaa tiedot buferiin ja palauttaa kirjoitetun pituuden.
- `decode_verify(pkt)` tarkistaa paketin pituuden, magic-arvon, version ja CRC32-tarkistuksen.

### `PunchCoordinator`

Läpilyönnin koordinoimisen täydellinen prosessi:

- `negotiate(signal, local, req_id)` vaihtaa `PunchProfile`-tietoja, määrittää `GlareRole`-roolin nonce-arvojen vertailun perusteella ja palauttaa etäpuolen profiilin, valitun menetelmän sekä roolin.
- `run_strategy(peer_key, role, ctx, strategy)` suorittaa käytännön takaisinvetoon, mustalle listalle ja symmetrisen läpilyönnin keskinäiseen sulkemiseen liittyvien lukkojen suojassa ja palauttaa `Vec<PunchedPath>`-tietueen.

`resolve_glare` on deterministinen samanaikaisen aloituksen ratkaisu. `PunchBackoff` lisää takaisinvetoaikaa eksponentiaalisesti epäonnistumisten myötä, `PunchBlacklist` estää väliaikaisesti vastapuolen yhteydenoton jatkuvien epäonnistumisten jälkeen ja `SymPunchLock` varmistaa, että vain yksi raskas symmetrinen läpilyönti suoritetaan kerrallaan.

### Sisäiset strategiat

- `ConePuncher`: Vaihtaa ehdokasosoitteita ja lähettää tutkapaketteja molempiin suuntiin. Soveltuu kartiomaisille NAT:ille.
- `SymPuncher`: `sym_to_cone()` käytetään kartiomaisen NAT:n yhteydessä symmetriseen NAT:aan ja `both_easy_sym()` käytetään, kun molempien osapuolten symmetrinen NAT on ennakoitavissa. Sisäisesti se käyttää `PortSpray`-mekanismia suihkuttaakseen yhteydenpyyntöjä ennustettujen porttien lähistölle.
- `TcpPuncher`: Käyttää samaa paikallista porttia TCP-yhteyden samanaikaiseen avaamiseen ja vahvistaa yhteyden.

Ne kaikki toteuttavat `PunchStrategy`-rajapinnan ja tarjoavat `method`, `signal_range`, `initiate` sekä `respond` -toiminnot, joita `PunchCoordinator` kutsuu.

### `PunchHost` ja `PunchSignal`

`PunchHost` abstrahoi I/O- ja kello-toiminnot: se varaa ja vapauttaa puskureita, sitoo UDP-yhteyden, sitoo porttipoolin, avaa TCP-yhteyden samanaikaisesti, nukkuu, hakee nykyisen ajan, käsittelee reflektio-osoitteita ja asettaa TTL-arvon. Todelliset toteutukset ovat `mpath-hio`-kirjaston `HioPunchHost` ja `ObfsPunchHost`, ja simuloitu toteutus on `SimPunchHost`.

`PunchSignal` edellyttää ainoastaan `ControlMsg`-viestien lähettämistä ja vastaanottamista. `CtlPunchSignal` pystyy soveltamaan mitä tahansa `mpath_ctl::ControlChannel`-toteutusta signaalikanavaksi.

### Liittyvät crate-t

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-tyypit ja vaiheaskel.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Hallintaviestit ja signaalikanavat.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Linkki- ja osoiteabstraktiot.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Todellinen socket-isäntä.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministinen isäntä ja NAT-simulaatio.
