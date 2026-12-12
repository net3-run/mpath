# NAT ხვრელის გაჭრის კოორდინაცია, რაუნტაიტ-გამოუდევსაჭირო

`mpath-punch` NAT-ის შემდეგ ორ მარშრუტს აკავშირებს: ცვლის ორივე მხარის NAT ტიპსა და კანდიდატურ მისამართებს, არჩევს პირდაპირი, კონუსური, სიმეტრიული ან რელე-სტრატეგიას და, დასკანების წარმატების შემდეგ, გასცემს სესიისთვის მზადყოფილ ლინკს; UDP-ის გამოუყენებლობისას შესაძლებელია TCP-ის თანაბრო გახსნის გამოყენება.

კრეტი თავისთავა არ ეხება სოკეტებსა და საათს; ყველა I/O ხორციელდება `PunchHost`-ის გავით, ყველა სიგნალიზაცია ინექტირდება `PunchSignal`-ის გავით, ამიტომ ერთი და იგივე სტრატეგია მუშაობს როგორც სინამდვილის `hio` რაუნტაიტზე [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), ისე დეტერმინირებულ სიმულატორში [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## გამოყენება და ინტერფეისი

```rust
//! ილუსტრირებს ხვრელის გაჭრის სტრატეგიის არჩევას ორივე მხარის NAT ტიპის მიხედვით და ხვრელის გაჭრის დასკანების პაკეტების ვერიფიკაციას.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // კონუსური NAT წინასწარმეტყველებელი სიმეტრიული NAT-ისთვის იყენებს სიმეტრიული მხარის პორტის წინასწარმეტყველებას
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // დასკანების პაკეტი ფიქსირებულია 32 ბაითზე, მოიცავს magic და CRC32 შემოწმებას
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // მეორე მხარე პასუხობს Pong-ით საკუთარი nonce-ით
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

სრული კოდი ნახე [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs)-ში.

### სტრატეგიის არჩევა

`select_punch_method(local, remote)` ორივე მხარის `NatType`-ს აბამს `UdpNatClass`-ში (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), შემდეგ გადასვლის ცხრილიდან იღებს `PunchMethod`-ს:

- `Direct`: ორივე მხარე საჯარო ქსელშია, პირდაპირი კავშირი.
- `Cone`: ნებისმიერი მხარე ღიაა ან ორივე კონუსურია.
- `SymToCone`: კონუსურისა და სიმეტრიულის კომბინაცია.
- `BothEasySym`: ორივე მხარე წინასწარმეტყველებელი ნაბიჯის სიმეტრიული NAT-ია.
- `TcpSimOpen`: მომხმარებელი, თუ UDP მარშრუტი ხელმისაწვდომი არ არის, ცალკე აირჩევს `TcpPuncher`-ს; გადასვლის ცხრილი ამ მეთოდს არ აბრუნებს.
- `RelayOnly`: ნებისმიერი მხარე უცნობია ან მტკიცე სიმეტრიულია, შესაძლებელია მხოლოდ რელეს გავლით.

### `PunchProfile` და კანდიდატური მისამართები

`PunchProfile` შეიცავს `nat`-ს, წინასწარმეტყველების ნაბიჯს `stride`-ს, კონფლიქტების გადაწყვეტისთვის `nonce`-ს და მაქსიმუმ `MAX_CANDIDATE_CNT` `Candidate`-ს. `Candidate` შედგება `LinkAddr`-დან, პრიორიტეტიდან და იმაგონებს, არის თუ არა რეფლექსიური მისამართი. ახორციელებს `Encode` / `Decode`, ამიტომ პირდაპირ შეიძლება ჩასმულ იქნას კონტროლის შეტყობინების მატარებელში.

### `PunchPacket`

ფიქსირებული 32-ბაითი დასკანების პაკეტი: magic-ისა და ვერსიის შემდეგ მოსდის `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, ბოლო 4 ბაითი — CRC32.

- `ping(session_token, sender_nonce, seq)` ქმნის დასკანებას.
- `pong(local_nonce)` ქმნის პასუხს.
- `encode_to(buf)` წერს და ბრუნავს სიგრძეს.
- `decode_verify(pkt)` შემოწმებს სიგრძეს, magic-ს, ვერსიასა და CRC32-ს.

### `PunchCoordinator`

ხვრელის გაჭრის კოორდინაციის სრული პროცესი:

- `negotiate(signal, local, req_id)` ცვლის `PunchProfile`-ს, `nonce`-ის ზომის მიხედვით განსაზღვრავს `GlareRole`-ს და ბრუნავს მესვეჯის profile-ს, არჩეულ მეთოდსა და როლს.
- `run_strategy(peer_key, role, ctx, strategy)` სტრატეგიას ახორციელებს backoff-ის, blacklist-ისა და სიმეტრიული ხვრელის გაჭრის mutex-ის დაცვაში, ბრუნავს `Vec<PunchedPath>`-ს.

`resolve_glare` — დეტერმინირებული ერთდროული ინიცირების გადაწყვეტაა. `PunchBackoff` წარუმატებლობების რაოდენობის მიხედვით ექსპონენციურ backoff-ს ახორციელებს, `PunchBlacklist` რიგითი წარუმატებლების შემდეგ დროებით აკრძალავს მეორე მხარეს, `SymPunchLock` უზრუნველყოფს, რომ ერთი მომენტიში მხოლოდ ერთი მძიმე სიმეტრიული ხვრელის გაჭრა მუშაობს.

### ჩაშენებული სტრატეგიები

- `ConePuncher`: კანდიდატური მისამართების ცვლის შემდეგ ორმხრივ დასკანებას სვამს, კონუსური NAT-ისთვის შესაფერისია.
- `SymPuncher`: `sym_to_cone()` კონუსურისა და სიმეტრიულის კომბინაციისთვის, `both_easy_sym()` ორივე წინასწარმეტყველებელი სიმეტრიული NAT-ისთვის; შიგნით `PortSpray`-ს იყენებს წინასწარმეტყველებული პორტის მახლობლად.
- `TcpPuncher`: იგივე ლოკალურ პორტს ამტყობს TCP-ის თანაბრო გახსნისა და კავშირის ვერიფიკაციისთვის.

ორივე `PunchStrategy`-ს ახორციელებს, აწვდის `method`-ს, `signal_range`-ს, `initiate`-სა და `respond`-ს, რომელსაც `PunchCoordinator` გამოიყენებს.

### `PunchHost` და `PunchSignal`

`PunchHost` I/O-სა და საათს აბსტრაქტირებს: ბაფერების გამოყოფა/თავისუფლება, UDP-ზე მიმაგრება, პორტის აკეფის მიმაგრება, TCP-ის თანაბრო გახსნა, ძვრის დრო, მიმდინარე დრო, რეფლექსიური მისამართი და TTL-ის დაყენება. სინამდვილის იმპლემენტაციები ნახე `mpath-hio`-ში: `HioPunchHost` და `ObfsPunchHost`, სიმულაციის იმპლემენტაცია — `SimPunchHost`.

`PunchSignal` მხოლოდ `ControlMsg`-ის გაგზავნასა და მიღებას მოითხოვს. `CtlPunchSignal` ნებისმიერ `mpath_ctl::ControlChannel`-ს სიგნალიზაციის არხად ადაპტირებს.

### დაკავშირებული კრეტები

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-ის ტიპები და ნაბიჯები.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): კონტროლის შეტყობინებები და სიგნალიზაციის არხები.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ლინკისა და მისამართის აბსტრაქციები.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：რეალური socket-ის ჰოსტი.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：დეტერმინისტული ჰოსტი და NAT-ის სიმულაცია.
