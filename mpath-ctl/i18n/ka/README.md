# საკონტროლო სიბრტყის დეკუპლირებული შეტყობინებები

განსაზღვრავს საკონტროლო სიბრტყის გაშვებისა და სიგნალიზაციის არხის აბსტრაქციას. ზედა დონე მხოლოდ უგზავნის და იღებს `ControlMsg` კონვერტსა და `PeerEndpoint` მისამართებს და არ უნდა იცოდეს NAT-ის, ჰოულ-პანჩინგის ან მონაცემთა სიბრტყის ტიპების შესახებ; როდესაც ქვედა დონეს ცვლით SSH-ით, რელეით ან მორგებული ტრანსპორტით, პროტოკოლის დონის კოდი არ იცვლება.

შეტყობინებები მარშრუტირდება `kind`-ის კუთვნილი სახელთა სივრცის მიხედვით, ხოლო მოთხოვნა და პასუხი დაკავშირებულია `req_id`-ით; დატვირთვას შეუძლია შეიცავდეს ნებისმიერ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ტიპს.

## გამოყენება და ინტერფეისი

```rust
//! აჩვენებს, თუ როგორ ცვლიან ორი მეხსიერებაში არსებული საკონტროლო არხი ControlMsg-ს და აკოდირებს/დეკოდირებს ენდპოინტსა და დატვირთვას.

use std::{
  cell::RefCell,
  collections::VecDeque,
  future::Future,
  pin::pin,
  ptr,
  rc::Rc,
  task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
};

use mpath_ctl::{
  ControlChannel, ControlMsg, Error, NS_SESSION, PeerEndpoint, Result, decode_payload,
  encode_payload_vec,
};

struct MemChannel {
  remote: PeerEndpoint,
  tx: Rc<RefCell<VecDeque<ControlMsg>>>,
  rx: Rc<RefCell<VecDeque<ControlMsg>>>,
}

impl ControlChannel for MemChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> Result<()> {
    self.tx.borrow_mut().push_back(msg.clone());
    Ok(())
  }

  async fn recv(&self) -> Result<ControlMsg> {
    self.rx.borrow_mut().pop_front().ok_or(Error::Closed)
  }

  async fn close(&self) -> Result<()> {
    Ok(())
  }
}

// no-op waker: მეხსიერებაში არსებული არხის future ყოველთვის დაუყოვნებლივ მზადაა
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: ცარიელი იმპლემენტაციის vtable არ ახდენს data მაჩვენებლის დერეფერენცირებას
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("მეხსიერების არხი არ დარჩება მოლოდინში"),
  }
}

fn main() -> Result<()> {
  let a_to_b = Rc::new(RefCell::new(VecDeque::new()));
  let b_to_a = Rc::new(RefCell::new(VecDeque::new()));
  let cli = MemChannel {
    remote: PeerEndpoint::direct(b"node-b"),
    tx: Rc::clone(&a_to_b),
    rx: Rc::clone(&b_to_a),
  };
  let srv = MemChannel {
    remote: PeerEndpoint::direct(b"node-a"),
    tx: b_to_a,
    rx: a_to_b,
  };

  // ნებისმიერი mpath-codec ტიპი შეიძლება დაიკოდიროს როგორც საკონტროლო შეტყობინების დატვირთვა.
  let payload = encode_payload_vec(&(7u32, "hi"))?;
  let msg = ControlMsg::new(*NS_SESSION.start(), 1, payload);
  assert!(msg.in_namespace(&NS_SESSION));

  block_ready(cli.send(&msg))?;
  let got = block_ready(srv.recv())?;
  let (id, text): (u32, String) = decode_payload(&got.payload)?;
  assert_eq!((id, text.as_str()), (7, "hi"));

  assert_eq!(srv.remote_endpoint(), &PeerEndpoint::direct(b"node-a"));
  block_ready(cli.close())?;
  Ok(())
}
```

### `ControlMsg`

`ControlMsg { kind, req_id, payload }` არის ერთადერთი მავთულზე გადასაცემი კონვერტი. კოდირდება როგორც `[u16 kind | u32 req_id | varint სიგრძე | payload]`; დატვირთვის ზედა ზღვარია `MAX_MSG_PAYLOAD` (64 KiB), ხოლო ლიმიტის გადაჭარბებისას ბრუნდება შეცდომა.

`new(kind, req_id, payload)` ქმნის შეტყობინებას; `in_namespace(&RangeInclusive<u16>)` ამოწმებს, ხვდება თუ არა `kind` მითითებულ სახელთა სივრცეში.

### სახელთა სივრცე

| მუდმივა         | ინტერვალი       | დანიშნულება                                                           |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | სესიის ხელის ჩამორთმევა და მრავალბილიკიანი მეტამონაცემების შეთანხმება |
| `NS_PUNCH`      | 0x0100..=0x01FF | ჰოულ-პანჩინგის კონფიგურაციის გაცვლა და ერთდროული გახსნის კოორდინაცია  |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | კონუსური NAT-ის მრავალპორტიანი ჰოულ-პანჩინგი                          |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | სიმეტრიული NAT-ის ნაბიჯობრივი პროგნოზირება და პორტების სკანირება      |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP-ის ერთდროული გახსნა                                               |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | აპლიკაციის მორგებული გაფართოებები                                     |

### `PeerEndpoint` და `EndpointKind`

`EndpointKind` არის `Direct`, `Relay`, `Ssh` ან `Custom(u8)` და წარმოადგენს ქვედა დონის ქსელს, რომელზეც იხსნება საკონტროლო არხი. `PeerEndpoint { kind, addr }` ინახავს გაუმჭვირვებელ მისამართის ბაიტებს; `new(kind, addr)`, `direct`, `relay`, `ssh` გამოიყენება კონსტრუირებისთვის; მისამართის ზედა ზღვარია `MAX_ENDPOINT_LEN` (1024 ბაიტი).

### `ControlChannel`

დამყარებულ საკონტროლო არხს მხოლოდ ოთხი ასინქრონული მეთოდის იმპლემენტაცია სჭირდება:

- `remote_endpoint()`: მოპირდაპირე მხარის მისამართი.
- `send(&ControlMsg)`: აგზავნის ერთ შეტყობინებას.
- `recv()`: იღებს შემდეგ შეტყობინებას; არხის დახურვისას აბრუნებს `Closed`-ს.
- `close()`: ხურავს არხს.

დაბრუნებულ future-ს არ აქვს `Send` შეზღუდვა; thread-per-core მოდელში მისი უშუალოდ გამოყენება შესაძლებელია.

### დატვირთვის კოდირება და დეკოდირება

- `encode_payload_vec(value)`: კოდირებს უშუალოდ heap-ზე, რაც აღმოფხვრის დროებით ბუფერს.
- `decode_payload::<T>(payload)`: დეკოდირებს სრულ დატვირთვას და უარყოფს ბოლოში დარჩენილ ბაიტებს.

### შეცდომები

`Error` მოიცავს კოდირების/დეკოდირების შეცდომას `Codec`, I/O შეცდომას `Io`, მორგებულ შეცდომას `Custom`, არხის დახურვას `Closed`, სიგრძის ლიმიტის გადაჭარბებას `TooLarge`, შეტყობინების ტიპის შეუსაბამობას `UnexpectedKind { expected, got }` და ტაიმაუტს `Timeout`.
