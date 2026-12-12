# Sincronização incremental de arquivos com múltiplos caminhos

`msync` é uma ferramenta de linha de comando para sincronização incremental, projetada para cenários com alta latência, perda aleatória de pacotes e distribuição de diretórios entre redes. Também pode ser utilizada como biblioteca incorporável.

Ela estabelece um canal de controle via [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) e inicia automaticamente o receptor no destino remoto, realizando transmissão simultânea por quatro canais através de pilhas duplas de redes públicas e redes overlay. Em caso de falha no "hole punching", reverte para a agregação TCP multiplexada do [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) e utiliza DPLPMTUD para sondar adaptativamente o MTU do caminho.

No plano de dados, utiliza fragmentação de conteúdo com FastCDC, comparação de resumos de intervalo, envio direto incremental com zero RTT e fluxo de quadros `Bytes` com zero cópia, adaptando a transmissão transparente com `zstd` à velocidade real da linha. O índice de diretórios é uma tabela plana ordenada com resumos de prefixo; a fragmentação de arquivos grandes, o hash raiz BLAKE3 e os resumos dos fragmentos são todos concluídos numa única passagem de leitura do disco.

## Comparação de desempenho

${ ./bench/overview.md }

## Instalação

Tanto o cliente quanto o receptor remoto precisam ter o `msync` instalado. Se não estiver instalado no destino remoto, a linha de comando retornará o código de saída `127` e exibirá uma mensagem de instalação:

```bash
cargo install msync
```

Ao integrar apenas como biblioteca de sincronização incremental assíncrona, é possível desativar a feature `cli` padrão no `Cargo.toml` (`default-features = false`).

## Uso

A sintaxe dos argumentos de posição é compatível com a de ferramentas comuns de sincronização de diretórios. Após a criação inicial do canal de controle via SSH, o "hole punching" e a transmissão simultânea são concluídos automaticamente:

```bash
# Enviar o diretório local para o destino remoto
msync -avz ./src user@host:/srv/assets

# Visualizar o plano de sincronização incremental e excluir logs e arquivos temporários
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Baixar do destino remoto para o diretório local
msync -avz user@host:/srv/assets ./dst
```

No modo de conexão direta, o destino remoto escuta em múltiplas portas UDP. O cliente precisa informar apenas um endereço de entrada, e durante a fase de handshake a conexão é automaticamente expandida para todas as portas:

```bash
# Escuta no destino remoto; :0 faz com que o sistema atribua uma porta e a mantenha fixa entre sessões
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Enviar, baixar ou sincronizar em ambas as direções
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Sondar o tipo de NAT local e os endereços candidatos de pilha dupla/overlay
msync probe
msync probe --json
```

### Biblioteca incorporável

```rust
//! Exemplo de uso de `StandaloneSecretAuth`, `bind_listener`, `serve_conn` e `run_pull` num runtime `hio` de thread única para realizar uma sincronização de pull em loopback local.

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## Segurança

O modo de conexão direta via UDP/TCP exige obrigatoriamente uma chave compartilhada (`--secret` ou `--secret-file`). Na ausência dela, o programa encerra com erro, sem recorrer ao valor padrão embutido. Para testes locais, é possível usar `--insecure-dev-secret`. Chamadas da biblioteca que não definirem `SyncConfig::session_key` gerarão um alerta e usarão a chave de desenvolvimento pública; em ambientes de produção, a chave deve ser fornecida explicitamente.

No plano de dados, a criptografia AES-256-GCM direcional é derivada da chave da sessão, com verificação por pacote e proteção contra replay. Quadros de controle adulterados ou falsificados são rejeitados já na fase de descriptografia. As chaves são mascaradas nas saídas `Debug` e zeradas durante a liberação.

A resolução dos caminhos de gravação utiliza como âncora o descritor de arquivo do diretório raiz da sincronização: no Linux, prioriza-se `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`; em outros sistemas Unix, verifica-se progressivamente com `O_NOFOLLOW` para evitar escape por meio de links simbólicos. Ainda existe uma janela de concorrência entre a verificação e a abertura subsequente do caminho. Para eliminar completamente o TOCTOU, seria necessário alterar as operações de leitura/gravação no disco para operações relativas a FDs completos, o que constitui uma melhoria futura.

## Cache de estado

O diretório `.msync/` dentro do diretório raiz da sincronização armazena os índices de fragmentos e a base de sincronização, permitindo pular arquivos não alterados. Os arquivos de estado incluem um sufixo de verificação de 16 bytes; após a gravação, são sincronizados com o disco e o diretório pai é atualizado. Caches corrompidos por queda de energia ou truncamento são descartados no carregamento e reconstruídos como numa primeira sincronização.

Apenas uma sessão de gravação pode estar ativa por diretório: o bloqueio é obtido via `File::try_lock` sobre `.msync/state.lock`, e uma segunda tentativa de gravação resulta em erro imediato. O modo de simulação não cria esse diretório.

## Parâmetros

### Parâmetros gerais

- `-a`, `--archive`: pré-configuração para sincronização de arquivo, marca de modo compatível, ativa a recursão de diretórios.
- `-r`, `--recursive`: escaneia diretórios recursivamente (ativado por padrão).
- `-z`: ativa a pré-configuração de compressão de transmissão com `zstd`.
- `-v`, `--verbose`: exibe detalhes estatísticos da transmissão.
- `-q`, `--quiet`: suprime saídas que não sejam erros.
- `-P`, `--progress`: exibe telemetria de progresso da transmissão.
- `-n`, `--dry-run`: simula o plano de sincronização, sem gravar ou excluir arquivos no disco.
- `--stall-timeout <SECS>`: interrompe a operação se nenhum byte incremental for recebido ou se a gravação no disco ficar inativa por mais de `SECS` segundos (padrão `60`; `0` desativa).
- `--exclude <PATTERN>`: exclui caminhos com base em padrões de coringa; pode ser especificado várias vezes.
- `--subdir <PATH>`: limita o escopo da sincronização a um subdiretório relativo.
- `--no-gitignore`: não lê o `.gitignore`.
- `--ignore-file <PATH>`: especifica um arquivo personalizado com regras de exclusão.
- `--delete`: sincroniza operações de exclusão para o destino.
- `--conflict <POLICY>`: define a política de resolução de conflitos; as opções são `newest` (padrão) ou `keep-both`.
- `--watch`: monitora continuamente as alterações no sistema de arquivos e realiza sincronizações incrementais.

### Transmissão e conexão

- `-p`, `--ssh-port <PORT>`: substitui a porta de conexão SSH.
- `-i`, `--identity <KEY_PATH>`: especifica uma chave privada SSH; pode ser repetido.
- `--remote-bin <BIN>`: caminho do `msync` a ser executado no destino remoto; o padrão é `msync`.
- `--strict-host-key <POLICY>`: política de chaves de host SSH; as opções são `accept-new` (padrão), `strict` ou `insecure`.
- `--tcp-only`: pula o "hole punching" UDP e, mediante coordenação via SSH, ativa a agregação TCP multiplexada do [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: número de portas UDP concorrentes para agregação, no intervalo `1..=8`; o padrão é `4`.
- `--tcp-conns <N>`: número de conexões TCP concorrentes no fallback TCP ou em modo `--tcp-only`, no intervalo `1..=6`; o padrão é `3`, compartilhando uma única porta de escuta aleatória.
- `--workers <N>`: número de threads de computação; `0` indica alocação automática.
- `--no-pin`: desativa a afinidade de núcleos de CPU.
- `--cc <MODE>`: modo de controle de congestionamento, com as opções `highspeed` (padrão), `smooth` e `balanced`.
- `--compress <LEVEL>`: nível do `zstd`, com as opções `auto` (padrão), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` e `high`.

### Autenticação e saída

- `--secret <TEXT>`: chave compartilhada para o modo de conexão direta.
- `--secret-ro`: autenticação com permissão de somente leitura.
- `--secret-file <PATH>`: lê a chave compartilhada a partir de um arquivo.
- `--insecure-dev-secret`: permite o uso de chaves de desenvolvimento integradas, destinadas apenas a testes locais.
- `--json`: envia a telemetria de transferência em formato JSON.
- `-V`, `--version`: exibe as informações de versão.

### Subcomandos

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: monitora o diretório especificado; `--once` equivale a `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: envia um diretório ou um único arquivo.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: baixa dados para um diretório local.
- `sync <LOCAL_DIR> <PEER>`: sincronização bidirecional.
- `probe`: exibe um perfil do NAT e das interfaces locais, podendo ser usado com `--json`.

## Detalhes da avaliação de desempenho

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Benchmark micro Criterion em máquina única (macOS arm64): uma passagem com carga mista de 64 MiB usando FastCDC + BLAKE3 alcança cerca de 966 MiB/s; a inserção de 100 mil índices planos leva cerca de 21,1 ms (4,7 milhões de itens/s).

${ ./bench/detail.md }
