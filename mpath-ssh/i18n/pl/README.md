# Przesyłanie przez interfejs zdalnego sterowania

`mpath-ssh` bezpośrednio implementuje stos protokołu SSHv2 na asynchronicznym środowisku wykonawczym `hio`, bez zależności od zewnętrznych podprocesów `ssh` ani `tokio`. Może uruchomić serwer po stronie zdalnej i przekazywać sygnały sterujące [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) za pomocą standardowego wejścia i wyjścia.

Obsługuje wymianę kluczy `curve25519-sha256`, szyfrowanie uwierzytelnione `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` oraz `aes128-gcm@openssh.com`, konfigurację OpenSSH i weryfikację hostów w `known_hosts`, a także `ssh-agent`, pliki kluczy i uwierzytelnianie hasłem.

## Użycie i interfejsy

```rust
//! Przykład analizy zdalnego celu, odczytu reguł konfiguracji OpenSSH, escape'owania poleceń zdalnych i inicjalizacji `SshTarget`.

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

### Analiza zdalnych celów

`parse_remote_spec` analizuje formaty `user@host:path`, `[ipv6]:path` oraz `ssh://`. `SshTarget` łączy ustawienia z `~/.ssh/config` (w tym `ProxyJump` i `RequestTTY`) z parametrami nadpisywanymi w wierszu poleceń, aby wygenerować ostateczny cel połączenia.

### Klient SSH i kanał wykonawczy

`SshClient` realizuje uzgadnianie transmisji na podstawie asynchronicznych strumieni TCP `hio` i obsługuje uwierzytelnianie za pomocą plików kluczy, `ssh-agent` lub hasła (wyjście `Debug` dla `SshAuthConfig` jest w pełni maskowane, a po zniszczeniu sesji zerowane są materiały kluczy AEAD, `Poly1305` i `PadRng`).

`SshExecChannel` otwiera na pojedynczym połączeniu zdalny kanał wykonawczy i dwukierunkowo odczytuje oraz zapisuje strumienie standardowe w oknach bajtowych; obsługuje iteracyjne wieloskokowe `ProxyJump` (z limitem głębokości 8) oraz inicjowaną przez klienta rotację kluczy KEX, uruchamianą po przekroczeniu limitu bajtów transmisji lub czasu. W trybie strict-KEX resetowane są numery porządkowe i budzone oczekujące zadania. Włączenie funkcjonalności `test-util` umożliwia eksport testowego substytutu `MockSshServer` gotowego do ponownego wykorzystania.

### Kanał sterujący

- `SshControlChannel`: tworzy `ControlChannel` na uwierzytelnionym `SshExecChannel`, odczytuje ramki rozpoczynające się od `MPCTL1\n` oraz wysyła i odbiera komunikaty sterujące [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) z prefiksem długości; jeśli po stronie zdalnej brakuje pliku wykonywalnego (kod wyjścia 127), zwraca błąd z informacją o konieczności instalacji.
- `StdioControlChannel`: implementacja po stronie serwera, która na podstawie potoków standardowego wejścia i wyjścia wysyła oraz odbiera komunikaty sterujące [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) z 4-bajtowym prefiksem długości w formacie big-endian.

### Polityka kluczy hosta

`HostKeyPolicy` kontroluje zachowanie podczas weryfikacji podpisów w `~/.ssh/known_hosts`: `Strict` wymusza ścisłe dopasowanie, `AcceptNew` akceptuje klucz przy pierwszym kontakcie i zapisuje go, a `Insecure` pomija weryfikację.
