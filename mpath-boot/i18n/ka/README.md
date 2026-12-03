# ორსტაკიანი დამტყევა და მრავალმარშრუტიანი სტარტი

`mpath-boot` გამოყოფს მრავალმარშრუტიანი აპლიკაციების დაკავშირების პროცესს ცალკე სტარტ-დონაში: STUN რეფლექცია, საჯარო და overlay/ლოკალური ქსელების ოთხ-არხიანი პარალელური დამტყევა, UDP რასა, TCP ერთდროული გახსნა და ქსელის გაქვვებისას პორტის ცვლილებითი სეზი, [msync](https://atomgit.com/net3/mpath/tree/main/msync)-ისა და [bbb](https://atomgit.com/net3/mpath/tree/main/bbb)-ს საზოგადო გასააზრებლად.

ფონდში გამოიყენება [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) და [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

კლიენტი RFC 8305-ის შესაბამისად ახორციელებს პარალელურ რეტროგრადს: UDP დამტყევის გაშვებიდან 200 ms შემდეგ ერთდროულად მოიკავებს ყველა TCP კანდიდატს; პირველი წარმატებული მოიგებს; UDP-ის ბლოკირების შემთხვევაში აღარელიანდა მთელ დამტყევის ფარეს. კანდიდატის პროფილი პირველ რიგში აკეთებს მხსვალ ინტერფეისის სკანირებას; საჯარო ან ULA IPv6-ის არარსებობის შემთხვევაში v6 STUN გამოიტოვება.

## გამოყენება და ინტერფეისი

```rust
//! აჩვენებს სოციალური პორტის ხედვის, ორსტაკიანი კანდიდატის პროფილისა და მარტივი/შეთბული მტანების კონსტრუქციას.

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
    // აგროვებს სოციალურ 4-არხიან UDP პორტებს და TCP მოსმენის პორტებს
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // აშენებს დამტყევის კანდიდატის პროფილს მეორე მხარის ხილვად IP-ს მიმართ, ასევე ამოიღებს UDP/TCP მისამართების სივრცეს
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // ნულოვანი კონფიგურაციის მარტივი ან შეთბული მტანები, მოგვიანებით დაკავშირებისთვის
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### გადაცემის მტანები

- `PlainCarrier`: პირდაპირი მარტივი UDP/TCP გადაცემა `HioLink`-ით.
- `ObfsCarrier`: ყოველ UDP/TCP ქვე-მარშრუტს ადევს `ObfsLink`-ს, სოციალური პორტის დე-მულტიპლექსირებისთვის.
- `AeadCarrier`: მიმართულების AES-256-GCM მტანები, ორი გასაღების სქემა მხოლოდ ერთხელ ივსება და `Rc`-ით სოციალურდება ყველა დამტყევის სოკეტთან.

### პორტების კოლექცია და კანდიდატის პროფილი

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: საჯარო და overlay ქსელების v4/v6 პარალელური არხების შეკავშირება და STUN რეფლექციის დასრულება.
- `SharedBootPool`: დემონ-პროცესის STUN გადმოქმედების, ლოკალური ქსელური ინტერფეისის ხედისა და მოსმენის პორტების კეში; `fetch_refresh` / `apply_refresh` ულოკო ფონდის ინკრემენტული განახლების მხარდაჭერით.
- გეიტივეის პორტის გადმოქმედება: გაშვებისას აღმოაჩენს ნაგულისხმევ გეიტივეის, RFC 6886 NAT-PMP / RFC 6887 PCP-ის მიხედვით ითხოვს UDP/TCP დამატვრას, ფონზე აახლებს დამატვრის დანარჩენი ვადის მიხედვით და განადგურებისას აბოლოვებს. ყოველი მოთხოვნა მოიცავ მოკლე დროის გასავად; გეიტივეის არარსებობა ან CI გარემო სტარტს არ დააფერხებს.

### დაკავშირება, გადაყენება და სეზი

- `boot_client_p2p` / `boot_server_p2p`: ერთი სესიის წერტილიდან-წერტილამდე ორსტაკიანი დაკავშირება და ფონური დამტყევის ცხელი კონვენსაცია.
- `boot_mux_client` / `mux_daemon_spray`: სოციალური დემონ-პორტზე მრავალსესიური შეთბული დაკავშირება, სიმეტრიული NAT-ის კოორდინირებული სპრეისა და TCP-ის ერთდროული გახსნა (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: ქსელის გადართვის შემდეგ ახალი UDP პორტით აღმოჩენას აკეთებს და გადატანს არსებულ მრავალმარშრუტიან სესიას.
