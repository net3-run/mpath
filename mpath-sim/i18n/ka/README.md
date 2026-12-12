# დეტერმინისტული ქსელებისა და NAT-ის სიმულატორი

`mpath-sim` მრავალგზიან პროტოკოლებს მთლიანად მეხსიერებაში ავლენს: ვირტუალური საათი დისკრეტულ მოვლენებს წინ წევს, 9-მდგომარეობიანი NAT-გეიტვეიი mapping-სა და ფილტრაციას გადაწყვეტს, ბმულები კონფიგურაციის შესაბამისად აკისრებს დაყოვნებას, პაკეტების დაკარგვასა და სიჩქარის შეზღუდვას; იგივე კოდი წუთობრივ WAN-სცენარებს მილიწამებში ასრულებს და შედეგები რეპროდუცირებადია.

მას არ აქვს მიბმა რეალურ ქსელურ კარტებზე და არც ასინქრონული რუნტაიმის დამოკიდებულება; `SimWorld`-ის მეშვეობით ხელმისაწვდომს ხდის კვანძებს, სოკეტებს, ბმულებსა და ნაპარხის შექმნის ჰოსტებს, რათა ერთეულოვანმა და რეგრესიულმა ტესტებმა ისინი პირდაპირ აამოქმედონ.

## გამოყენება და ინტერფეისები

```rust
//! ნაჩვენებია, როგორ სრულდება ხელის შეწერა და ერთი ნაკადის გადაცემა დეტერმინისტულ ვირტუალურ ქსელში.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // ფიქსირებული თესლი პაკეტების დაკარგვას, დრიფტსა და დროის თანმიმდევრობას სრულად რეპროდუცირებადს ხდის
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // ვირტუალურ სოკეტს ვაბმთ და სერვერის საჯარო მისამართს ვიღებთ
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ვირტუალურ დროს ყოველ 2 ms-ით ვწინ წევთ, სანამ ორივე მხარე ხელს არ შეიწერს
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // ერთ ნაკადს ვგზავნით და მოპირდაპირე მხარეს ვკითხულობთ, ბოლოს კი FIN-ით ვასრულებთ
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("ვირტუალური დრო: {:?}, მიღებულია {} ბაიტი", world.elapsed(), got.len());
  Ok(())
}
```

სრული კოდი ხელმისაწვდომია [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)-ში.

### `SimWorld`

`SimWorld::new(seed)` ქმნის კლონირებად სამყაროს ჰანდლს; ერთი და იგივე თესლი და ოპერაციების მიმდევრობა ერთნაირ შედეგს იძლევა.

- `add_node` / `add_node_with_nat`: კვანძსა და NAT-ის ქცევას ამატებს და კვანძის ID-ს აბრუნებს.
- `bind_socket` / `bind_socket_with_mtu`: კვანძზე ვირტუალურ UDP ან TCP სოკეტს აბამს.
- `node_pub_addr`: კვანძის NAT-ის mapping-ის შემდეგ მიღებულ საჯარო მისამართს იღებს.
- `set_node_profile` / `set_socket_profile`: ბმულის პარამეტრებს ცვლის.
- `set_blackout` / `set_socket_blackout`: ბმულის გაწყვეტას სიმულირებს.
- `rebind_nat`: კვანძს ახალ საჯარო IP-ს აძლევს, რითაც როვინგის სცენარებს ფარავს.
- `node_stat`: დაგროვილ მიღებულ-გადაცემულ მონაცემებს, პაკეტების დაკარგვასა და ECN-ის მრიცხველებს კითხულობს.
- `now` / `elapsed` / `advance_by` / `step`: ვირტუალურ დროს წინ წევს.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: პაკეტების ჩაწერასა და თითოეული პაკეტის სათაურების ტრასირებას უზრუნველყოფს.

### `LinkProfile`

ერთმხრივი ბმულის ფიზიკურ და ოპერატორულ მახასიათებლებს აღწერს; ნაგულისხმევ მნიშვნელობებს აქვს 20 ms-იანი, „წმინდა" ბმული:

- `prop_delay`, `jitter`: გავრცელების დაყოვნება და ერთგვაროვანი დრიფტი.
- `bw_bps`, `queue_byte_cap`: DropTail-ის მჭიდრო ზოლის გამტარუნარიანობა და რიგის ზედა ზღვარი.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: ერთსიჩქარიანი ან ორსიჩქარიანი ნაგვის კონტეინერი, რომელიც შეიძლება პაკეტებს აგდებდეს ან ECN-ს ანიჭებდეს.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: დამოუკიდებელი პაკეტების დაკარგვა და Gilbert-Elliott-ის ბურსტული დაკარგვა.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: რიგის დარღვევა და მძიმე კუდის დროის მწვერვალები.
- `ack_compress_span`: პატარა ACK-ების გაერთიანება.
- `blackout`, `block_udp`, `mtu`: ბმულის გაწყვეტა, მხოლოდ UDP-ის ბლოკირება და გზის MTU-ის შავი ხვრელი.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel-ის აქტიური რიგის მართვა.
- `tcp_rto`: რეგულარული TCP-ის მატარებელში სეგმენტის დაკარგვის შემდეგ ხელახლა გაგზავნის დალოდების დრო.

`SimLinkStat` აჯამებს თითოეული მიმართულებით გადაცემულ და მიღებულ ბაიტებსა და პაკეტებს, ასევე შემთხვევითი, რიგის, ნაგვის კონტეინერის, NAT-ის, MTU-ს, CoDel-ის, შავი ხვრელის მიერ დაკარგულ პაკეტებს, ECN-ის მარკირებებსა და TCP-ის ხელახლა გაგზავნის მრიცხველებს.

### `SimNat`

`SimNat` არის `NatType`-ის მიხედვით მარშრუტიზებული რეალური მდგომარეობის გეიტვეიი: კონუსური NAT-ისთვის ავლენს ენდპოინტებზე დამოუკიდებელ mapping-ს, სიმეტრიული NAT-ისთვის კი მიმართულების ტუპლის მიხედვით პორტებს უნიშნავს; ამასთან, შესაბამისად ახორციელებს ენდპოინტზე დამოუკიდებელ, მისამართზე დამოკიდებულ და პორტზე დამოკიდებულ შემომავალ ფილტრაციას. `with_port_range` mapping-ის პორტების დიაპაზონს ამცირებს ან აფართოებს, რაც მკაცრად სიმეტრიული სცენარების შესაქმნელად გამოიყენება.

### სესიების მართვა

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: სესიების წყვილის მიღება-გადაცემასა და ტაიმერებს წინ წევს.
- `drive_flow_li(world, flow_li, step)`: ერთდროულად აწინდებს `SimFlow`-ის მრავალ ჯგუფს, რომლებიც ერთსა და იმავე მჭიდრო ზოლის კვანძს იყენებენ.
- `run_pair(world, future_a, future_b, max_sim_dur)`: ვირტუალურ დროზე ორ future-ს პარალელურად ამოწმებს, რაც ნაპარხის შექმნისა და მსგავსი ასინქრონული პროცესებისთვისაა შესაფერისი.

### ნაპარხის შექმნა და რელე

`world.host(node_id)` აბრუნებს `SimPunchHost`-ს, რომელიც ახორციელებს `mpath_punch::PunchHost`-ს და რეალურ ნაპარხის შექმნის სტრატეგიებს სიმულირებულ კვანძებზე ავლენს. `SimControlPair::new(world, ep_a, ep_b, one_way)` ქმნის გავრცელების დაყოვნებით აღჭურვილ საკონტროლო არხების წყვილს და ამავე დროს ახორციელებს `ControlChannel`-სა და `PunchSignal`-ს.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ნებისმიერ ბმულს 4-ბაიტიან `ChannelData` სათაურს უმატებს და არხის მიხედვით რელე-ტრაფიკს მრავალჯერადს ხდის; `RelayQueue::push_drop_oldest` და `PushOutcome` უზრუნველყოფს შეზღუდულ რიგსა და პაკეტების გადარჩევის სტრატეგიას, ხოლო `ChannelDataHdr` სათაურების კოდირებასა და დეკოდირებას ახორციელებს.

### პაკეტების ჩაწერა და ტრასირება

`PcapWriter`-ს შეუძლია libpcap-ის ფორმატში ჩაწერა, რაც Wireshark-ით შემოწმებას აადვილებს; `SimPacketTrace` ყოველ გაგზავნილ პაკეტს აფიქსირებს კვანძის, ტიპის, ნომრისა და სიგრძის მიხედვით, რაც დანამატებისა და FEC-ის პროპორციის დადასტურებისთვის გამოიყენება.

### დაკავშირებული crate-ები

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：სინჯის ქვეშ მყოფი sans-I/O სესია.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：კავშირისა და ბუფერის აბსტრაქციები.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT ტიპების განსაზღვრა.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：ნახვრეტის გაკეთების სტრატეგიის სიმულაციურ ჰოსტზე შესრულება.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：იმავე სესიის რეალურ runtime-ზე განხორციელება.
