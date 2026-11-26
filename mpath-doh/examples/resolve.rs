use aok::{OK, Void};
use mpath_doh::{DohCfg, DohResolver};
use qio::Runtime;

fn main() -> Void {
  Runtime::new()?.block_on(async {
    let resolver = DohResolver::new(DohCfg::default());
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
