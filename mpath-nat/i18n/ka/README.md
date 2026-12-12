# NAT-ის ქცევის კლასიფიკაცია და STUN-ის კოდირება/დეკოდირება

`mpath-nat` არის I/O-ს გარეშე მომუშავე NAT-ის განსაზღვრის ბიბლიოთეკა: STUN-ის გამოკვლევით მიღებულ მისამართებს 9 ტიპის NAT-ქცევად აჯგუფებს და პორტის ოფსეტის მიხედვით ადგენს, არის თუ არა სიმეტრიული NAT პროგნოზირებადი და შესაძლებელია თუ არა პირდაპირ ხვრელის გაკეთება.

იგივე crate ასევე გვაწვდის RFC 5389 STUN Binding შეტყობინებების კოდირებასა და დეკოდირებას, NAT-PMP-ისა და PCP-ის პორტის მისამართების შეტყობინებების გაანალიზებას, ასევე პარალელური გამოკვლევისთვის ხელახლა გამოსაყენებელი EWMA-სა და ჰეჯირების დაგვიანების გამოთვლას.

## გამოყენება და ინტერფეისი

```rust
//! STUN Binding შეტყობინებების კოდირებისა და დეკოდირების, ასევე NAT-ის ქცევის კლასიფიკაციის დემონსტრაცია.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // მოთხოვნის კოდირება და უკუკითხვა, FINGERPRINT-ისა და ველების შესაბამისობის შემოწმება
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // მისამართის შემცველი პასუხის აგება და დეკოდირება
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // დაკვირვების შედეგებით NAT-ის ქცევის განსაზღვრა: მისამართი უცვლელია და IP/პორტის ცვლილებაზე პასუხი არ მოსულა
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

სრული კოდი იხილეთ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)-ში.

### `NatType`

9 მნიშვნელობის მქონე ენუმერაცია, რომელიც შეესაბამება RFC 5780-ს და პროგნოზირებადი ნაბიჯის მქონე სიმეტრიულ NAT-ს:

- `OpenInternet`: ლოკალური საჯარო მისამართი და მისამართი ერთნაირია.
- `NoPat`: საჯარო IP, თუმცა პორტი 1:1-ის პრინციპით შეცვლილია.
- `FullCone`, `Restricted`, `PortRestricted`: ენდპოინტისგან დამოუკიდებელი მისამართის მქონე კონუსური NAT-ები; განსხვავება შემომავალი ფილტრაციის პირობებშია.
- `Symmetric`: მისამართის პორტი დანიშნულების მისამართის მიხედვით იცვლება, ოფსეტი პროგნოზირებადი არ არის.
- `SymUdpFirewall`: უშვებს მხოლოდ იმ დანიშნულებებს, რომლებზეც უკვე არსებობს გამავალი ჩანაწერი; თავად მისამართი დანიშნულების მიხედვით არ იცვლება.
- `SymmetricEasyInc`, `SymmetricEasyDec`: პორტი ფიქსირებული დადებითი/უარყოფითი ნაბიჯით იზრდება, პროგნოზირებადია და პორტების სპრეისთვის გამოიყენება.

განსაზღვრის დამხმარეები: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. სერიალიზაციისთვის გამოიყენება `as_u8` / `from_u8`, განხორციელებულია `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` იღებს ერთი გამოკვლევის ყველა საწყის დაკვირვებას:

- `local_addr`: ლოკალური ბაინდინგის მისამართი.
- `mapped_primary`: მთავარი STUN ენდპოინტის მიერ მოხსენიებული გარეგანი მისამართი.
- `mapped_other`: იმავე ლოკალური socket-იდან მეორე STUN ენდპოინტის მოთხოვნით მიღებული მისამართი.
- `mapped_stun_li`: მოთხოვნების რიგის მიხედვით ჩაწერილი რამდენიმე დამოუკიდებელი STUN მისამართი.
- `recv_change_ip_port`, `recv_change_port`: მოვიდა თუ არა RFC 5780-ის IP/პორტის შეცვლის პასუხი.
- `port_sample_li`: რამდენიმე თანმიმდევრული ბაინდინგით მიღებული მისამართის პორტები, რომლებიც ნაბიჯის დასადგენად გამოიყენება.

`NatClassifier::classify(&input)` აბრუნებს `NatReport { nat, mapped, stride }`-ს. `stride` არის დადგენილი პორტის ნაბიჯი; თუ მისი დადგენა შეუძლებელია, მნიშვნელობა 0-ია.

### STUN შეტყობინებები

`StunReq` აღნიშნავს Binding Request-ს; ველებია 12-ბაიტიანი `tx_id`, `change_ip`, `change_port` და `add_fingerprint`. `encode_to(&mut buf)` წერს შეტყობინებას და აბრუნებს სიგრძეს, `decode_from(pkt)` ამოწმებს magic cookie-სა და FINGERPRINT-ს. `StunResp` შეიცავს `mapped`-სა და `other`-ს — ორ არასავალდებულო ენდპოინტს; კოდირებისა და დეკოდირების ინტერფეისი იგივეა.

### პორტის მისამართების დაყენება

- `MapRequest` + `MapProtocol`: `encode_natpmp` ქმნის NAT-PMP მოთხოვნას, `encode_pcp` — PCP მოთხოვნას.
- `decode_natpmp_map` / `decode_pcp_map`: აანალიზებს პასუხს და აბრუნებს `MapLease`-ს ან `PcpMapResponse`-ს.
- `renew_after_sec`: ქირის ვადის მიხედვით იძლევა განახლების დროს.

### დაგვიანების შეფასება

`EwmaRtt` იყენებს `record_ok(rtt_us)`-ს წარმატებული ნიმუშების დასაკეცად (alpha არის 1/4), `record_fail(now_ns)` ექსპონენციალურად იხევს უკან და გადადის გაციების რეჟიმში, `in_cooldown` ამოწმებს, ჯერ კიდევ გაციების რეჟიმშია თუ არა.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` იღებს RTT-ის p75-ს, ამრავლებს 1.5-ზე და ათავსებს მოცემულ ინტერვალში; გამოიყენება პარალელური მოთხოვნების ჰეჯირების დაგვიანებად; ნიმუშების არარსებობისას აბრუნებს `fallback`-ს.

### დაკავშირებული crate-ები

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ბინარული კითხვა-წერა და `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): კლასიფიკაციის შედეგების გამოყენებით ხვრელის გაკეთების სტრატეგიის არჩევა.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9-მდგომარეობიანი NAT-კარიბჭის სიმულაცია.
