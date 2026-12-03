# Terminal multiplataforma de múltiplos caminhos para redes instáveis

`bbb` é um terminal interativo multiplataforma para redes instáveis e ferramenta de execução de comandos em linha única. Ele usa [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) para o bootstrap do plano de controle SSH e inicia automaticamente sessões remotas; via [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) tenta simultaneamente hole-punching UDP em quatro canais (IPv4/IPv6 públicos, overlay e LAN) e agregação TCP compartilhada, enquanto [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) fornece sincronização de estado, transparência de estilo de cursor e previsão local de teclas.

Todas as sessões compartilham o mesmo pool de portas do daemon em segundo plano. Após alternância entre Wi-Fi e rede celular ou interrupção temporária, o hole-punching é reiniciado automaticamente e a sessão original é restaurada, sem necessidade de sair do terminal remoto ou recarregar o `tmux`.

## Comparativo de desempenho

${ ./bench/overview.md }

## Instalação

Execute `bbb` simultaneamente nas duas extremidades. Após a construção neste repositório, a distribuição pode ser configurada via `~/.config/action`, ou compile diretamente localmente:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Uso

A sintaxe de login interativo e comandos em linha única é idêntica à do `ssh`; ao encontrar TTY e comandos remotos, o PTY é atribuído ou ignorado automaticamente conforme as convenções do SSH.

```bash
# Login interativo no terminal remoto
bbb user@host

# Execução de comando em linha única remoto (sem PTY)
bbb user@host ls -la

# Forçar PTY para programa interativo remoto
bbb -t user@host tmux attach

# Conexão direta em porta daemon conhecida e UUID de sessão, sem SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Reiniciar o daemon remoto (executar após atualizar o bbb remoto)
bbb --restart user@host

# Reiniciar apenas o daemon local
bbb --restart

# Verificar processo bbb local, conexões e status de hole-punching
bbb --status

# Verificar simultaneamente o status do host remoto (snapshot único via SSH)
bbb --status user@host

# Saída legível por máquina
bbb --status --json
```

Quando os protocolos de bootstrap do cliente e do `bbb` remoto forem incompatíveis, uma mensagem de incompatibilidade de versão é reportada diretamente na fase de bootstrap, sem degradação silenciosa. Após atualizar os binários em ambas as extremidades, use `bbb --restart user@host` para que o daemon remoto adote o novo binário; o reinício terminará as sessões em execução naquele daemon.

### Parâmetros de linha de comando

- `-t`, `--tty`: Força a alocação de pseudo-terminal mesmo quando um comando remoto está especificado.
- `-T`, `--no-tty`: Desativa a alocação de pseudo-terminal, não pode ser combinado com `-t`.
- `-p`, `--port <PORT>`: Sobrepõe a porta SSH remota.
- `-i`, `--identity <PATH>`: Especifica o caminho da chave privada SSH.
- `--ssh-host-key <POLICY>`: Política de chave de host SSH, opções: `strict`, `accept-new` (padrão), `no`.
- `--remote-bin <BIN>`: Nome do executável `bbb` iniciado remotamente via SSH, padrão `bbb`.
- `--predict <MODE>`: Previsão de eco local, opções: `always` (padrão), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Número de portas UDP vinculadas simultaneamente por família de endereços, intervalo `1..=8`, padrão `4`.
- `--tcp-only`: Desativa hole-punching UDP, usa diretamente o canal TCP compartilhado.
- `--timeout <SEC>`: Segundos após ausência de heartbeats e pacotes antes de revertar o PTY da sessão remota, padrão `86400`, `0` desativa.
- `--daemon-idle <SEC>`: Segundos após a contagem de sessões chegar a zero antes que o daemon termine e remova o socket, padrão `60`, `0` mantém residente.
- `--sock <PATH>`: Sobrepõe o caminho do socket Unix do daemon de nível de usuário local.
- `--restart`: Reinicia o daemon de nível de usuário; com `[user@]host` reinicia via SSH naquela máquina, sem argumento reinicia localmente.
- `--direct <ADDR>`: Conecta diretamente ao endpoint UDP/TCP de um daemon em execução, sem SSH.
- `--uuid <HEX>`: Chave de sessão hexadecimal de 32 dígitos, usada em conjunto com `--direct`.
- `--status`: Exibe o status do daemon local e das sessões; com `[user@]host` também exibe o status remoto.
- `--json`: Exibe os resultados de `--status` ou `--ls` em JSON.
- `--daemon`: Inicia explicitamente em modo de daemon de porta compartilhada em segundo plano.
- `--serve-session`: Executa o bootstrap de frames `MPCTL1` via stdin/stdout, delegando uma única sessão ao daemon de nível de usuário.
- `--ls`: Lista as sessões vivas no daemon de nível de usuário local.
- `--attach <ID>`: Reanexa ao PTY de uma sessão viva local e sincroniza a tela a partir do frame 0; no TTY, `Ctrl-^ d` preserva a sessão remota e desanexa, `Ctrl-^ .` desconecta.
- `--kill <ID>`: Termina a sessão viva correspondente ao ID hexadecimal de 32 dígitos especificado.

### Verificação de status

`bbb --status` lê snapshots versionados que cada processo escreve no diretório de execução, por padrão `<socket 目录>/bbb-stat/<pid>.stat`, atualizados a cada segundo e removidos 30 s após a saída do processo ou perda de contato. Assim:

- `--status` não adiciona novos pacotes IPC com o daemon, portanto não há acoplamento de versão de protocolo;
- o status pode ser lido mesmo com o daemon em estado de bloqueio ou antes da recuperação da rede;
- o tamanho do snapshot tem um limite fixo, a tabela de caminhos é limitada a 32 entradas, sem crescimento linear com o número de caminhos.

A saída é dividida em três seções: `daemon` lista portas de escuta, contagem de sessões e política de saída por inatividade; `client` lista o par, duração da sessão, fase, rtt/perda, transferências acumuladas e número de caminhos; `paths` lista por slot o tipo de lane, status, rtt, perda, janela, em trânsito, transferências acumuladas e endereços local/remoto. Em um terminal, a exibição é colorida por status; em ambiente não-terminal ou com `--json`, a saída é em texto puro ou JSON.

### Recuperação em rede instável

A recuperação está habilitada por padrão, sem configuração necessária. O silêncio de 600 ms no cliente é considerado perda de contato, e a recuperação segue a ordem:

1. Repetir hole-punching com o último endereço candidato conhecido (UDP, orçamento de 2,5 s);
2. Simultaneamente tentar conexão direta na porta TCP compartilhada do par, o primeiro a ter sucesso prevalece;
3. Se ambos falharem, reiniciar o bootstrap via SSH: iniciar `--serve-session` remoto, trocar os perfis de hole-punching mais recentes de ambas as partes, o servidor repete o hole-punching para o novo endereço do cliente e adiciona o novo link dinamicamente à mesma sessão mpath (uuid inalterado, PTY remoto e estado de fluxo preservados).

O critério de perda de contato é baseado em pacotes recebidos pelo cliente. Para evitar falsos positivos em sessões ociosas, o daemon envia forçadamente uma sincronização de status (PTY) ou heartbeat de 2 bytes (exec) a cada segundo quando ocioso e responde imediatamente a cada heartbeat do cliente; apenas silêncio bidirecional real dispara a recuperação. O passo 3 depende da conexão TCP de saída comum via SSH para renegociar endereços candidatos; o `CreateSession` do servidor para o mesmo uuid é idempotente, apenas repete o hole-punching sem reconstruir a sessão. Orçamento total de 60 s por tentativa de recuperação; após falha, backoff de 2/3/5/8/10 s.

Quando a sessão no servidor já não existe (ex.: `--timeout` remoto expirou ou o daemon foi reiniciado), o re-bootstrap cria uma nova sessão; o `conv_id` do link antigo não corresponde mais e a recuperação falha; nesse caso, use `bbb --restart user@host` para limpar e reconectar.

Chaves de diagnóstico (não configurar em uso normal): `BBB_ROAM_TEST_SEC=<s>` força uma recuperação quando a sessão atinge esse segundo; `BBB_ROAM_TEST_SSH_ONLY=1` pula os dois primeiros passos e usa apenas o re-bootstrap via SSH.

### Daemon e segurança

- O diretório do socket é validado quanto ao dono e permissão `0700` após normalização; o próprio socket é `0600`.
- Antes do primeiro pacote, clientes com UID diferente são bloqueados via `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- O daemon apenas assume sockets obsoletos cujo caminho de `--sock` corresponda exatamente ao seu e cujo par já tenha saído ou não esteja respondendo.
- No Linux, usa `pidfd_open` + `pidfd_send_signal`; em outros Unix, a identidade é revalidada em segundo plano, eliminando TOCTOU causado por reuso de PID.
- Entrada do PTY, stdin de exec (Unix) e fila de saída do daemon têm limite de backpressure de 4 MiB, evitando bloqueios ou sobrecarga do sistema.

## Detalhes de benchmark de desempenho

${ ./bench/detail.md }
