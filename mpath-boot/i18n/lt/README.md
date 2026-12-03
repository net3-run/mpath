# Dvigubo steko angų pramušimas ir daugiakelpio ryšio paleidimas

`mpath-boot` išskiria daugiakelpių programų ryšio užmezgimo procesą į atskirą paleidimo sluoksnį: STUN atspindžio gavimą, vienalaikį keturių kanalų angų pramušimą viešajame tinkle ir virštinkle / vietiniame tinkle, UDP lenktynes, vienu metu atliekamą TCP atidarymą ir klajojimą keičiant prievadą nutrūkus tinklo ryšiui; juo bendrai naudojasi [msync](https://atomgit.com/net3/mpath/tree/main/msync) ir [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Veikimui naudoja [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ir [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klientas pagal RFC 8305 vykdo lygiagretų atsarginį ryšio užmezgimą: praėjus 200 ms nuo UDP angos pramušimo pradžios vienu metu inicijuoja ryšį su visais TCP kandidatais; laimi pirmasis, kuriam pavyksta, o užblokavus UDP nebelaukiama, kol pasibaigs visas angų pramušimo langas. Kandidatų profiliui sudaryti pirmiausia nuskaitomos vietinio kompiuterio sąsajos; jei nėra viešojo arba ULA IPv6 adreso, v6 STUN praleidžiamas.

## Naudojimas ir sąsajos

```rust
//! Pateikiamas bendro prievado rodinio, dvigubo steko kandidatų profilio ir nešifruoto / maskuojamojo nešiklio kūrimo pavyzdys.

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // Apibendrinami bendrai naudojami keturių kanalų UDP prievadai ir TCP klausymosi prievadas
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Pagal kitai pusei matomą IP sudaromas angų pramušimo kandidatų profilis ir išgaunami UDP/TCP adresų sąrašai
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Vėlesniam ryšio užmezgimui skirtas konfigūracijos nereikalaujantis nešifruotas arba maskuojamasis nešiklis
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Perdavimo nešikliai

- `PlainCarrier`: tiesiogiai naudoja `HioLink` nešifruotą UDP/TCP perdavimą.
- `ObfsCarrier`: kiekvienam UDP/TCP pokeliui taiko `ObfsLink`, pritaikydamas bendro prievado demultipleksavimui.
- `AeadCarrier`: kryptinis AES-256-GCM nešiklis; abu raktų tvarkaraščiai išskleidžiami tik vieną kartą, o `Rc` juos padalija visiems angų pramušimo lizdams.

### Prievadų telkinys ir kandidatų profilis

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: susieja viešojo tinklo ir virštinklio v4/v6 lygiagrečiuosius kanalus bei užbaigia STUN atspindžio gavimą.
- `SharedBootPool`: podėlyje saugo demono STUN susiejimus, vietinių tinklo plokščių rodinį ir klausymosi prievadus; `fetch_refresh` / `apply_refresh` palaiko laipsnišką fono atnaujinimą be užraktų.
- Šliuzo prievadų susiejimas: paleidimo metu iš karto tikrinamas numatytasis šliuzas, pagal RFC 6886 NAT-PMP / RFC 6887 PCP paprašoma UDP/TCP nuomų, fone jos pratęsiamos pagal nuomos terminą ir atlaisvinamos sunaikinus objektą. Kiekvienai užklausai nustatomas trumpas laukimo laikas, todėl neesant šliuzo arba CI aplinkoje paleidimas neblokuojamas.

### Ryšio užmezgimas, multipleksavimas ir klajojimas

- `boot_client_p2p` / `boot_server_p2p`: vienos sesijos P2P dvigubo steko ryšio užmezgimas ir greitas foninių angų pramušimo procesų suvedimas.
- `boot_mux_client` / `mux_daemon_spray`: kelių sesijų maskuojamųjų ryšių užmezgimas bendrame demono prievade, koordinuotas simetrinio NAT paketų purškimas ir vienu metu atliekamas TCP atidarymas (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: perėjus į kitą tinklą nauju UDP prievadu atlieka zondavimą ir perkelia esamą daugiakelpio ryšio sesiją.
