# Mesej satah kawalan ternyahganding

Takrifkan abstraksi saluran permulaan dan persinyalan satah kawalan. Lapisan atas hanya menghantar dan menerima sampul `ControlMsg` serta alamat `PeerEndpoint`, tidak perlu mengetahui NAT, tebukan lubang atau jenis satah data; apabila lapisan bawah ditukar kepada SSH, geganti atau pengangkutan tersuai, kod lapisan protokol tidak berubah.

Mesej dihalakan mengikut ruang nama bagi `kind`, dan `req_id` digunakan untuk mengaitkan permintaan dengan respons; muatan boleh membawa sebarang jenis [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Penggunaan dan Antara Muka

```rust
//! Menunjukkan dua saluran kawalan dalam memori bertukar ControlMsg, serta mengekod dan menyahkod titik akhir dan muatan.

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

// Waker tanpa operasi: future saluran dalam memori sentiasa sedia serta-merta
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable pelaksanaan kosong tidak akan menyahrujuk penuding data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Saluran dalam memori tidak akan tertunda"),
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

  // Sebarang jenis mpath-codec boleh dikodkan sebagai muatan mesej kawalan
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

`ControlMsg { kind, req_id, payload }` ialah satu-satunya sampul wayar. Dikodkan sebagai `[u16 kind | u32 req_id | varint panjang | payload]`, had muatan `MAX_MSG_PAYLOAD` (64 KiB), melebihi had mengembalikan ralat.

`new(kind, req_id, payload)` membina mesej; `in_namespace(&RangeInclusive<u16>)` menentukan sama ada `kind` berada dalam ruang nama yang ditentukan.

### Ruang nama

| Pemalar         | Julat           | Kegunaan                                                             |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Genggaman sesi dan rundingan metadata berbilang laluan               |
| `NS_PUNCH`      | 0x0100..=0x01FF | Pertukaran konfigurasi tebukan lubang dan penyelarasan buka serentak |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Tebukan lubang berbilang port bagi NAT kon                           |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Ramalan langkah NAT simetri dan pengimbasan port                     |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Buka serentak TCP                                                    |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Pelanjutan tersuai aplikasi                                          |

### `PeerEndpoint` dan `EndpointKind`

`EndpointKind` ialah `Direct`, `Relay`, `Ssh` atau `Custom(u8)`, mewakili rangkaian lapisan bawah yang memulakan saluran kawalan. `PeerEndpoint { kind, addr }` menyimpan bait alamat legap, `new(kind, addr)`, `direct`, `relay`, `ssh` digunakan untuk membina; had alamat `MAX_ENDPOINT_LEN` (1024 bait).

### `ControlChannel`

Saluran kawalan yang telah dibina hanya perlu melaksanakan empat kaedah tak segerak:

- `remote_endpoint()`: alamat rakan sebaya.
- `send(&ControlMsg)`: menghantar satu mesej.
- `recv()`: menerima mesej seterusnya, mengembalikan `Closed` apabila saluran ditutup.
- `close()`: menutup saluran.

Future yang dikembalikan tidak mempunyai kekangan `Send`, model benang setiap teras boleh menggunakannya secara terus.

### Pengekodan dan Penyahkodan Muatan

- `encode_payload_vec(value)`: mengekod terus pada timbunan, menjimatkan penimbal sementara.
- `decode_payload::<T>(payload)`: menyahkod muatan penuh, menolak bait mengekori.

### Ralat

`Error` merangkumi ralat pengekodan/penyahkodan `Codec`, ralat I/O `Io`, ralat tersuai `Custom`, saluran ditutup `Closed`, panjang melebihi had `TooLarge`, jenis mesej tidak sepadan `UnexpectedKind { expected, got }` dan tamat masa `Timeout`.
