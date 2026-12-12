# Còmhdhail cruth-smachd iomallach

Tha `mpath-ssh` a' cur stac-phròtacal SSHv2 an gnìomh gu dìreach air àrd-ùrlar co-fharpaiseach `hio`, gun eisimeileachd air fo-phròiseas `ssh` taobh a-muigh no air `tokio`. Faodaidh e frithealaiche a thogail air an taobh iomallach agus comharran-smachd [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) a ghiùlan tro in-putadh agus às-bhualadh àbhaisteach.

Tha e a' toirt taic do mhalairt-iuchraichean `curve25519-sha256`, crioptachadh dearbhaidh `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` agus `aes128-gcm@openssh.com`, dearbhadh host OpenSSH agus `known_hosts`, agus `ssh-agent`, iuchraichean-faileaidh agus dearbhadh facal-faire.

## Cleachdadh is eadar-aghaidhean

```rust
//! Demo a' mìneachadh amas iomallach, a' leughadh riaghailtean co-chòrdail OpenSSH, a' fuasgladh àithne iomallach agus a' toiseachadh `SshTarget`.

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshTarget, parse_remote_spec, parse_ssh_config,
  shell_quote,
};

fn main() -> aok::Result<()> {
  let spec = parse_remote_spec("deploy@edge.example.com:/data/assets");
  let RemoteSpec::Remote {
    user,
    host,
    port,
    path,
  } = spec
  else {
    return Err(aok::anyhow!("expected remote SSH spec"));
  };

  let config_txt = "\
Host edge.example.com
  HostName 203.0.113.10
  User ops
  Port 2222
  StrictHostKeyChecking accept-new
";
  let rule_li = parse_ssh_config(config_txt);
  let target = SshTarget::resolve_with_rules(
    &host,
    user.as_deref(),
    port,
    None,
    Some(HostKeyPolicy::AcceptNew),
    &rule_li,
  );
  assert_eq!(target.user, "deploy");
  assert_eq!(target.hostname, "203.0.113.10");
  assert_eq!(target.port, 2222);

  let _auth = SshAuthConfig::default();
  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  println!("target={} remote_cmd={}", target.hostname, remote_cmd);
  aok::OK
}
```

### Mìneachadh amasan iomallach

Tha `parse_remote_spec` a' mìneachadh cruthan `user@host:path`, `[ipv6]:path` agus `ssh://`. Bidh `SshTarget` a' cothlamadh `~/.ssh/config` (a' gabhail a-steach `ProxyJump` agus `RequestTTY`) agus paramadairean còmhdhail-lìne gus amas ceangail deireannach a chruthachadh.

### Neach-cleachdaidh SSH agus sianal gnìothaich

Tha `SshClient` a' crìochnachadh làmh-shàbhalaidh còmhdhail stèidhichte air sruth TCP co-fharpaiseach `hio`, agus a' toirt taic do iuchraichean-faileaidh, `ssh-agent` no dearbhadh facal-faire (tha às-bhualadh `Debug` de `SshAuthConfig` gu tur air a dhì-cheadachadh; nuair a thèid an seiseadh a sgrios, thèid stuthan-iuchraichean AEAD, `Poly1305` agus `PadRng` a ghlanadh gu neoni).

Tha `SshExecChannel` a' fosgladh sianal gnìothaich iomallach air aon cheangal, a' leughadh agus a' sgrìobhadh nan sruthan àbhaisteach ann an dà thaobh a rèir uinneig bhaidsean; tha e a' toirt taic do `ProxyJump` ioma-ghreimleach (crìoch doimhneachd 8) agus do mhalairt-iuchraichean KEX proghramail aig an neach-cleachdaidh, a thèid a bhrosnachadh le bhaidsean còmhdhail no ùine. Fo strict-KEX, thèid an t-àireamh-sreath ath-shuidheachadh agus thèid gnìomhan a tha a' feitheamh a dhùsgadh. Ma chuireas tu an comas `test-util`, faodar `MockSshServer` deuchainn ath-chleachdte a às-mhalairt.

### Sianal smachd

- `SshControlChannel`: Cruthaicheas e `ControlChannel` air `SshExecChannel` air a dhearbhadh mar-thà, a' leughadh fhrèam-tòiseachaidh `MPCTL1\n` agus a' cur is a' gabhail teachdaireachdan smachd [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) le ro-làimh-fhaid; ma tha an sgrìobhainn-inntrigidh a dhìth air an taobh iomallach (còd-èalaidh 127), thèid mearachd le comhairle stàlaidh a tilleadh.
- `StdioControlChannel`: Implementation air taobh an fhrithealaiche, a' cleachdadh pìoban in-putaidh agus às-bhualaidh àbhaisteach gus teachdaireachdan smachd [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) le ro-làimh-fhaid 4 bhaidsean mòr-òrdugh a chur is a ghabhail.

### Poileasaidh iuchraichean-ostaidh

Tha `HostKeyPolicy` a' smachdachadh giùlan dearbhaidh iuchraichean-ostaidh `~/.ssh/known_hosts`: `Strict` airson co-fhreagairt teann, `AcceptNew` airson earbsa a thoirt dha an toiseach agus a sgrìobhadh a-steach, agus `Insecure` airson an dearbhadh a leigeil seachad.
