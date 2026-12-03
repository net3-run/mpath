# ડ્યુઅલ-સ્ટેક પંચિંગ અને મલ્ટી-પાથ બૂટસ્ટ્રેપ

`mpath-boot` મલ્ટી-પાથ એપ્લિકેશનનું કનેક્શન સ્થાપન પ્રક્રિયા સ્વતંત્ર બૂટસ્ટ્રેપ સ્તરમાં અલગ કરે છે: STUN રિફ્લેક્શન, પબ્લિક નેટવર્ક અને ઓવરલે/ઇન્ટરનેટનલ ચાર-ચેનલ સમાંતર પોર્ટ પંચિંગ, UDP રેસ, TCP સિમલ્ટેનિયસ ઓપનિંગ અને નેટવર્ક કટથી પોર્ટ રોમિંગ — જે [msync](https://atomgit.com/net3/mpath/tree/main/msync) અને [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) બંને માટે સાંકળવામાં આવે છે.

નીચેના પર [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) અને [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) નો ઉપયોગ થાય છે.

ક્લાયન્ટ RFC 8305 પ્રમાણે સમાંતર ફોલબેક કરે છે: UDP પંચિંગ શરૂ થયા પછી 200 ms બાદ બધા TCP કાન્ડિડેટ્સ પર સંકેત આપવામાં આવે, જે ઝડપથી સફળ થાય તે જીતે; UDP અવરોધિત હોય તો આખો પંચિંગ વિન્ડો રાહ ન લેવામાં આવે. કાન્ડિડેટ પ્રોફાઇલ પહેલા લોકલ ઇન્ટરફેસ સ્કેન કરે છે; જો પબ્લિક અથવા ULA IPv6 ન હોય તો v6 STUN ટપકાવાય છે.

## ઉપયોગ અને ઇન્ટરફેસ

```rust
//! શેર કરેલ પોર્ટ ડ્રી, ડ્યુઅલ-સ્ટેક કાન્ડિડેટ પ્રોફાઇલ અને પ્લેન/ઓબફસ્કેટેડ કારિયર બનાવવાની રજૂઆત.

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
    // શેર કરેલ ચાર-લેન UDP પોર્ટ અને TCP લિસનિંગ પોર્ટનો સંકેલિત
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // વિરોધી પક્ષની દૃશ્યમન IP માટે પંચિંગ કાન્ડિડેટ પ્રોફાઇલ બનાવો, અને UDP/TCP ઍડ્રેસ ટેબલો કાઢો
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // પછળનું કનેક્શન સ્થાપિત કરવા માટે શૂન્ય-કન્ફિગ્યુરેશન પ્લેન અથવા ઓબફસ્કેટેડ કારિયર
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ટ્રાન્સપોર્ટ કારિયર

- `PlainCarrier`: `HioLink` નો સીધો પ્લેન UDP/TCP ટ્રાન્સપોર્ટ.
- `ObfsCarrier`：દરેક UDP/TCP સબ-પાથ પર `ObfsLink` લાગુ પાડે, શેર પોર્ટ ડીમલ્ટિપ્લેક્સિંગ માટે યોગ્ય.
- `AeadCarrier`: દિશા-આધારિત AES-256-GCM કારિયર, બે સેટ કી-સ્કેજ્યુલિંગ ફક્ત એક વાર વિસ્તારવામાં આવે છે અને `Rc` દ્વારા બધા પંચિંગ સોકેટ્સમાં શેર કરવામાં આવે છે.

### પોર્ટ પૂલ અને કાન્ડિડેટ પ્રોફાઇલ

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: પબ્લિક નેટવર્ક અને ઓવરલે/ઇન્ટરનેટનલની v4/v6 સમાંતર ચેનલ્સ બાંધે અને STUN રિફ્લેક્શન પૂર્ણ કરે.
- `SharedBootPool`: ડેમોનની STUN મેપિંગ, લોકલ નિક કાર્ડ ડ્રી અને લિસનિંગ પોર્ટ કેશ કરે છે; `fetch_refresh` / `apply_refresh` લોક-મુક્ત બેકગ્રાઉંડ વર્ધક રિફ્રેશ સમર્થિત કરે છે.
- ગેટવે પોર્ટ મેપિંગ: શરૂઆતે ડિફૉલ્ટ ગેટવે શોધે, RFC 6886 NAT-PMP / RFC 6887 PCP પ્રમાણે UDP/TCP લીઝ માંગે, બેકગ્રાઉંડમાં લીઝ સમય મુજબ નવીનીકરણ કરે છે અને ડિસ્પોઝલ વખતે મુક્ત કરે છે. દરેક રિક્વેસ્ટ ટૂંકા ટાઇમઆઉટ સાથે હોય છે, ગેટવે ન હોય અથવા CI પર્યાવરણમાં બૂટસ્ટ્રેપ અવરોધિત ન થાય.

### કનેક્શન, રિયુઝ અને રોમિંગ

- `boot_client_p2p` / `boot_server_p2p`: સિંગલ-સેશન પોઈન્ટ-ટુ-પોઈન્ટ ડ્યુઅલ-સ્ટેક કનેક્શન અને બેકગ્રાઉંડ પંચિંગ હોટ કન્વર્જ.
- `boot_mux_client` / `mux_daemon_spray`: શેર ડેમોન પોર્ટ પર મલ્ટી-સેશન ઓબફસ્કેટેડ કનેક્શન, સિમેટ્રિક NAT કો-ઓપરેટિવ સ્પ્રે અને TCP સિમલ્ટેનિયસ ઓપનિંગ (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: નેટવર્ક બદલાયા પછી નવી UDP પોર્ટથી પ્રોબ કરીને અસ્તિત્વમાં રહેલો મલ્ટી-પાથ સેશન ખસેડે.
