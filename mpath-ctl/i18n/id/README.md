# Pesan bidang kontrol yang terpisah

Mendefinisikan abstraksi kanal sinyal dan startup bidang kontrol. Lapisan atas hanya mengirim/menerima envelope `ControlMsg` dan alamat `PeerEndpoint`, tanpa perlu mengetahui NAT, hole punching, atau tipe data plane; saat lapisan bawah diganti dengan SSH, relay, atau transport kustom, kode lapisan protokol tidak berubah.

Pesan dirutekan berdasarkan namespace tempat `kind` berada, dengan `req_id` mengaitkan permintaan dan respons; payload dapat membawa tipe [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) apa pun.

## Penggunaan dan antarmuka

```rust
//! Mendemonstrasikan dua kanal kontrol in-memory yang bertukar ControlMsg, serta mengodekan/mendekode endpoint dan payload.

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

// Waker tanpa operasi: future pada kanal in-memory selalu langsung siap
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable dengan implementasi kosong tidak akan melakukan dereferensi pada pointer data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("kanal in-memory tidak akan pernah tertunda"),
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

  // Tipe mpath-codec apa pun dapat dikodekan sebagai payload pesan kontrol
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

`ControlMsg { kind, req_id, payload }` adalah satu-satunya envelope di jalur kabel. Dikodekan sebagai `[u16 kind | u32 req_id | varint panjang | payload]`, dengan batas payload `MAX_MSG_PAYLOAD` (64 KiB); jika melebihi batas, mengembalikan error.

`new(kind, req_id, payload)` membuat pesan; `in_namespace(&RangeInclusive<u16>)` menentukan apakah `kind` berada dalam namespace yang ditentukan.

### Namespace

| Konstanta       | Rentang         | Kegunaan                                                               |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Handshake sesi dan negosiasi metadata multipath                        |
| `NS_PUNCH`      | 0x0100..=0x01FF | Pertukaran konfigurasi hole punching dan koordinasi pembukaan simultan |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Hole punching multi-port pada NAT kerucut                              |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Prediksi langkah dan pemindaian port pada NAT simetris                 |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Pembukaan simultan TCP                                                 |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Ekstensi kustom aplikasi                                               |

### `PeerEndpoint` dan `EndpointKind`

`EndpointKind` adalah `Direct`, `Relay`, `Ssh`, atau `Custom(u8)`, yang menunjukkan jaringan lapisan bawah untuk memulai kanal kontrol. `PeerEndpoint { kind, addr }` menyimpan byte alamat opaque; `new(kind, addr)`, `direct`, `relay`, `ssh` digunakan untuk membuat; batas alamat `MAX_ENDPOINT_LEN` (1024 byte).

### `ControlChannel`

Kanal kontrol yang sudah terbentuk hanya perlu mengimplementasikan empat metode asinkron:

- `remote_endpoint()`: alamat peer.
- `send(&ControlMsg)`: mengirim satu pesan.
- `recv()`: menerima pesan berikutnya; mengembalikan `Closed` saat kanal ditutup.
- `close()`: menutup kanal.

Future yang dikembalikan tidak memiliki batasan `Send`, sehingga model thread per core dapat langsung menggunakannya.

### Pengodean dan pendekodean payload

- `encode_payload_vec(value)`: mengodekan langsung di heap, menghindari buffer sementara.
- `decode_payload::<T>(payload)`: mendekode payload secara utuh, menolak byte tambahan di akhir.

### Error

`Error` mencakup error codec `Codec`, error I/O `Io`, error kustom `Custom`, kanal ditutup `Closed`, panjang melebihi batas `TooLarge`, tipe pesan tidak sesuai `UnexpectedKind { expected, got }`, dan timeout `Timeout`.
