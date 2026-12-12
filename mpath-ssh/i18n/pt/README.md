# Transmissão da interface de controle remoto

`mpath-ssh` implementa diretamente a pilha de protocolos SSHv2 sobre a runtime assíncrona `hio`, sem depender de subprocessos externos do `ssh` ou do `tokio`. Ele pode iniciar o servidor no lado remoto e transmitir sinais de controle do [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) por meio da entrada e saída padrão.

Suporta troca de chaves `curve25519-sha256`, criptografia autenticada com `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` e `aes128-gcm@openssh.com`, configuração do OpenSSH e verificação de hosts em `known_hosts`, além de `ssh-agent`, arquivos de chave e autenticação por senha.

## Uso e interfaces

```rust
//! Demonstra como analisar o alvo remoto, ler as regras de configuração do OpenSSH, escapar comandos remotos e inicializar um `SshTarget`.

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

### Análise do alvo remoto

O `parse_remote_spec` analisa formatos como `user@host:path`, `[ipv6]:path` e `ssh://`. O `SshTarget` combina o arquivo `~/.ssh/config` (incluindo `ProxyJump` e `RequestTTY`) com parâmetros de linha de comando para gerar o destino final da conexão.

### Cliente SSH e canal de execução

O `SshClient` realiza o handshake de transmissão com base em fluxos TCP assíncronos do `hio` e suporta autenticação por arquivo de chave, `ssh-agent` ou senha (a saída de depuração de `SshAuthConfig` mascara completamente os dados sensíveis; ao encerrar a sessão, as chaves de AEAD, `Poly1305` e `PadRng` são zeradas).

O `SshExecChannel` abre um canal de execução remoto em uma única conexão, permitindo leitura e escrita bidirecionais dos fluxos padrão por meio de janelas de bytes. Ele suporta múltiplos saltos iterativos via `ProxyJump` (com limite de profundidade de 8) e rotação ativa de chaves KEX pelo cliente, acionada por bytes transmitidos ou tempo decorrido. Em modo strict-KEX, o contador é redefinido e as tarefas em espera são despertadas. A ativação da feature `test-util` permite exportar um mock reutilizável, o `MockSshServer`, para testes.

### Canal de controle

- `SshControlChannel`: estabelece um `ControlChannel` sobre um `SshExecChannel` já autenticado, lê o cabeçalho `MPCTL1\n` e envia/recebe mensagens de controle do [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) prefixadas por seu comprimento. Se o arquivo executável não estiver disponível no lado remoto (código de saída 127), retorna um erro com instruções de instalação.
- `StdioControlChannel`: implementação do servidor que envia e recebe mensagens de controle do [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) por meio de um pipe de entrada e saída padrão, com prefixo de 4 bytes em ordem big-endian indicando o comprimento.

### Política de chaves de host

A `HostKeyPolicy` controla o comportamento de verificação de assinaturas do `~/.ssh/known_hosts`: `Strict` exige correspondência exata, `AcceptNew` concede confiança na primeira conexão e grava a chave, e `Insecure` pula a verificação.
