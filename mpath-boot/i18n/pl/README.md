# Przebicie tunelu dual-stack i bootstrap wielościeżkowy

`mpath-boot` wyodrębnia proces nawiązywania połączenia w aplikacjach wielościeżkowych do niezależnej warstwy bootstrap: odbijanie STUN, równoległe przebijanie tunelu w czterech kanałach (internet publiczny oraz sieć nakładkowa/internalna), wyścig UDP, jednoczesne otwieranie TCP oraz roaming z wymianą portu przy utracie połączenia — współdzielony przez [msync](https://atomgit.com/net3/mpath/tree/main/msync) i [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Warstwa niższa korzysta z [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) oraz [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klient stosuje równoległy fallback zgodnie z RFC 8305: 200 ms po starcie przebijania tunelu UDP równocześnie wykonuje dzwonienie do wszystkich kandydatów TCP; wygrywa ten, kto pierwszy nawiże połączenie, a gdy UDP jest blokowane, nie oczekuje do końca okna przebijania tunelu. Profil kandydatur najpierw skanuje interfejsy lokalne; brak IPv6 publicznego lub ULA skutkuje pominięciem STUN v6.

## Użycie i interfejs

```rust
//! Przykład: budowa widoku wspólnego portu, profilu kandydatur dual-stack oraz nośnika jawnego/obfusowanego.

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
    // Agregacja wspólnych czterotorowych portów UDP i portów nasłuchu TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Budowa profilu kandydatur do przebijania tunelu względem widocznych IP strony przeciwnej oraz ekstrakcja listy adresów UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Nośnik jawny lub obfusowany zero-konfiguracji, przeznaczony do wyboru przy kolejnym nawiązaniu połączenia
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Nośniki transportu

- `PlainCarrier`: bezpośredni jawny transport UDP/TCP przez `HioLink`.
- `ObfsCarrier`: zastosowanie `ObfsLink` dla każdej podścieżki UDP/TCP, dostosowane do demultipleksacji wspólnego portu.
- `AeadCarrier`: kierunkowy nośnik AES-256-GCM; dwa zestawy planów kluczy są rozszerzane tylko raz i współdzielone przez `Rc` dla wszystkich gniazd przebijania tunelu.

### Pule portów i profile kandydatur

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: wiązanie równoległych kanałów v4/v6 dla internetu publicznego i sieci nakładkowej oraz wykonanie odbicia STUN.
- `SharedBootPool`: buforowanie map STUN demona, widoku lokalnych interfejsów sieciowych oraz portów nasłuchu; `fetch_refresh` / `apply_refresh` obsługują inkrementalne odświeżanie w tle bez blokad.
- Mapowanie portów bramki: przy starcie wykrywa domyślną bramkę, wnosi o najem UDP/TCP zgodnie z RFC 6886 NAT-PMP / RFC 6887 PCP, w tle odnawia najem przed wygaśnięciem i uwalnia go przy destrukcji. Każde żądanie ma krótki timeout; brak bramki lub środowisko CI nie blokują bootstrapu.

### Nawiązywanie połączenia, współużytkowanie i roaming

- `boot_client_p2p` / `boot_server_p2p`: pojedyncze połączenie P2P dual-stack dla jednej sesji oraz gorące agregowanie tlowego przebijania tunelu.
- `boot_mux_client` / `mux_daemon_spray`: wielosesyjne obfusowane nawiązywanie połączenia na wspólnym porcie demona, skoordynowany spray przez NAT symetryczny oraz jednoczesne otwieranie TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: po przełączeniu sieci wykrywa nowy port UDP i migruje istniejącą wielościeżkową sesję.
