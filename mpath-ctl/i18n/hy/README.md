# Ապակապակցված կառավարման հարթության հաղորդագրություններ

Սահմանում է կառավարման հարթության գործարկման և ազդանշանային ալիքների աբստրակցիա։ Վերին շերտը միայն ուղարկում և ստանում է `ControlMsg` ծրարներ և `PeerEndpoint` հասցեներ. պետք չէ իմանալ NAT-ը, անցքերի բացումը կամ տվյալների հարթության տեսակները. երբ ստորին շերտը փոխարինվում է SSH-ով, ռելեով կամ օգտատերական տրանսպորտով, արձանագրային շերտի կոդը չի փոփոխվում։

Հաղորդագրությունները երթուղվում են ըստ `kind`-ի պատկանող անվանատարածքի, `req_id`-ով կապակցվում են հարցումներն ու պատասխանները. բեռը կարող է կրել ցանկացած [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) տեսակ։

## Օգտագործում և ինտերֆեյս

```rust
//! Ցուցադրում է երկու հիշողության մեջ գտնվող կառավարման ալիքների փոխանակում ControlMsg-ներով, ինչպես նաև վերջնակետերի և բեռների կոդավորում ու վերծանում։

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

// Անգործող waker. Հիշողության ալիքի future-ը միշտ անմիջապես պատրաստ է
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: Դատարկ իրականացման vtable-ը չի ապահղորդի data ցուցիչը
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Հիշողության ալիքը չի կասեցվի"),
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

  // mpath-codec-ի ցանկացած տեսակ կարող է կոդավորվել որպես կառավարման հաղորդագրության բեռ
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

`ControlMsg { kind, req_id, payload }`-ը միակ ցանցային ծրարն է։ Կոդավորվում է որպես `[u16 kind | u32 req_id | varint երկարություն | payload]`, բեռի վերին սահմանը `MAX_MSG_PAYLOAD`-ն է (64 KiB), սահմանը գերազանցելիս վերադարձվում է սխալ։

`new(kind, req_id, payload)`-ը կառուցում է հաղորդագրություն. `in_namespace(&RangeInclusive<u16>)`-ը որոշում է, արդյոք `kind`-ը գտնվում է նշված անվանատարածքում։

### Անվանատարածք

| Հաստատուն       | Միջակայք        | Նպատակ                                                                      |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Սեսիայի ձեռքսեղմում և բազմուղի մետատվյալների համաձայնեցում                  |
| `NS_PUNCH`      | 0x0100..=0x01FF | Անցքերի բացման կարգավորումների փոխանակում և միաժամանակյա բացման համակարգում |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Կոնաձև NAT-ի բազմապորտ անցքերի բացում                                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Սիմետրիկ NAT-ի քայլի կանխատեսում և պորտերի սկանավորում                      |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP-ի միաժամանակյա բացում                                                   |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Հավելվածի օգտատերական ընդլայնում                                            |

### `PeerEndpoint` և `EndpointKind`

`EndpointKind`-ը `Direct`, `Relay`, `Ssh` կամ `Custom(u8)` է՝ ներկայացնում է կառավարման ալիքը գործարկող ստորին ցանցը։ `PeerEndpoint { kind, addr }`-ը պահում է անթափանց հասցեի բայթերը. `new(kind, addr)`, `direct`, `relay`, `ssh`-ը օգտագործվում են կառուցելու համար. հասցեի վերին սահմանը `MAX_ENDPOINT_LEN`-ն է (1024 բայթ)։

### `ControlChannel`

Հաստատված կառավարման ալիքը պետք է իրականացնի ընդամենը չորս ասինխրոն մեթոդ՝

- `remote_endpoint()`՝ հեռավոր կողմի հասցեն։
- `send(&ControlMsg)`՝ ուղարկել մեկ հաղորդագրություն։
- `recv()`՝ ստանալ հաջորդ հաղորդագրությունը, ալիքի փակման դեպքում վերադարձնում է `Closed`։
- `close()`՝ փակել ալիքը։

Վերադարձված future-ը չունի `Send` սահմանափակում, մեկ միջուկի համար մեկ թել մոդելը կարող է օգտագործել այն ուղղակիորեն։

### Բեռի կոդավորում/վերծանում

- `encode_payload_vec(value)`՝ կոդավորել ուղղակիորեն heap-ի վրա՝ խուսափելով ժամանակավոր բուֆերից։
- `decode_payload::<T>(payload)`՝ վերծանել ամբողջ բեռը, մերժել վերջում ավելորդ բայթերը։

### Սխալներ

`Error`-ը ներառում է կոդավորում/վերծանման սխալ `Codec`, I/O սխալ `Io`, օգտատերական սխալ `Custom`, ալիքի փակում `Closed`, երկարության գերազանցում `TooLarge`, հաղորդագրության տեսակի անհամապատասխանություն `UnexpectedKind { expected, got }` և ժամանակի սպառում `Timeout`։
