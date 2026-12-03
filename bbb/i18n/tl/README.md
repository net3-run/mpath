# Multi-platform, multi-path terminal para sa mahinang network

`bbb` ay cross-platform na weak-network interactive terminal at single-line command execution tool. Gamit ang [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh), naglala ng SSH control plane bootstrapping at awtomatikong nagpapatupad ng remote session; gamit ang [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot), sabay-sabay na sinusubukan ang public IPv4 / IPv6, overlay at LAN na apat na channel na UDP hole-punching at shared TCP aggregation; ang [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) naman ang nagbibigay ng state synchronization, cursor style passthrough, at local key prediction.

Nagbabahagi ang lahat ng session ng iisang background daemon port pool. Kapag lumipat ang Wi-Fi at cellular network o may panandayang network disconnection, awtomatikong muling pupunch at magre-recover ng dating session, walang kailangang exit ang remote terminal o i-reload ang `tmux`.

## Paghahambing ng Pagganap

${ ./bench/overview.md }

## Pag-install

Patakbuhin ang `bbb` sa dalawang dulo. Matapos i-build sa repo na ito, maaaring i-distribute ayon sa `~/.config/action` setting, o direktang i-compile nang lokal:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Paggamit

Ang syntax ng interactive login at single-line command ay kapareho sa `ssh`; kapag tumugot sa TTY at remote command, awtomatikong ma-allocate o ma-skip ang PTY ayon sa SSH convention.

```bash
# Interaktibong pag-remote terminal login
bbb user@host

# Pag-eexecute ng remote single-line command (walang PTY allocation)
bbb user@host ls -la

# Pilitin ang PTY allocation para sa remote interactive program
bbb -t user@host tmux attach

# Direktang i-connect sa known daemon port at session UUID nang walang SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# I-restart ang remote daemon (ipagawa matapos i-upgrade ang remote bbb)
bbb --restart user@host

# I-restart lang ang local daemon
bbb --restart

# Tingnan ang local bbb process, connection, at hole-punching status
bbb --status

# Sabay-sabay tingnan ang remote host status (isang snapshot via SSH)
bbb --status user@host

# Machine-readable output
bbb --status --json
```

Kapag hindi magkapareho ang bootstrapping protocol ng client at remote `bbb`, direktang mag-i-report ng version mismatch sa bootstrapping phase, hindi silently magsusubaybayan. Matapos i-upgrade ang parehong binaries, gamitin ang `bbb --restart user@host` para palitan ang remote daemon ng bagong binary; ang restart ay titapos ang mga session na tumatakbo sa daemon na iyon.

### Mga Parameter ng Command Line

- `-t`, `--tty`: Pilitin ang pseudo-terminal allocation kahit may nakasaing remote command.
- `-T`, `--no-tty`: I-disable ang pseudo-terminal allocation, hindi maaaring gamitin kasama ang `-t`.
- `-p`, `--port <PORT>`: Palitan ang remote SSH port.
- `-i`, `--identity <PATH>`: Tukuyin ang SSH private key path.
- `--ssh-host-key <POLICY>`: SSH host key policy, mga pagpipilian: `strict`, `accept-new` (default), `no`.
- `--remote-bin <BIN>`: Pangalan ng `bbb` executable na ilala ng remote via SSH, default ay `bbb`.
- `--predict <MODE>`: Local echo prediction, mga pagpipilian: `always` (default), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Bilang ng UDP ports na sabay-sabay na i-bind sa bawat address family, saklaw na `1..=8`, default ay `4`.
- `--tcp-only`: I-disable ang UDP hole-punching, gamitin ang shared TCP channel.
- `--timeout <SEC>`: Bilang ng segundo bago ma-reclaim ang remote session PTY pagkalagpas ng zero heartbeat at zero data packet contact, default ay `86400`, `0` ay hindi ma-reclaim.
- `--daemon-idle <SEC>`: Bilang ng segundo bago lumabas ang daemon at ma-remove ang socket pagkatapos maging zero ang session count, default ay `60`, `0` ay laging naka-run.
- `--sock <PATH>`: Palitan ang local user-level daemon Unix socket path.
- `--restart`: I-restart ang user-level daemon; kapag may `[user@]host`, ma-restart via SSH ang host na iyon; kung wala, ma-restart ang local machine.
- `--direct <ADDR>`: Walang SSH, direktang i-connect sa UDP/TCP endpoint ng tumatakbong daemon.
- `--uuid <HEX>`: 32-digit hex session key na gamitin kasama ang `--direct`.
- `--status`: I-output ang local daemon at session status; kapag may `[user@]host`, kasama rin ang remote status.
- `--json`: I-output ang `--status` o `--ls` result sa JSON format.
- `--daemon`: Eksplisitong patakbuhin sa background shared port daemon mode.
- `--serve-session`: Gamitin ang standard input/output para sa `MPCTL1` frame bootstrapping, ilipat ang single session sa user-level daemon.
- `--ls`: I-list ang mga buhay na session sa local user-level daemon.
- `--attach <ID>`: Muling i-attach sa buhay na session PTY ng local machine, at full-screen sync mula sa frame 0; sa TTY, maaaring gamitin ang `Ctrl-^ d` para panatihin ang remote session at mag-detach, `Ctrl-^ .` para mag-disconnect.
- `--kill <ID>`: Itapat ang specific na 32-digit hex session ID na buhay na session.

### Pagsusuri ng Katayuan

Ang `bbb --status` ay bumabasa ng versioned snapshot na isinulat ng bawat process sa runtime directory, default na `<socket 目录>/bbb-stat/<pid>.stat`, in-update bawat segundo, ma-clear kapag lumabas ang process o 30 segundo ang walang signal. Kaya:

- Walang bagong IPC message sa pagitan ng `--status` at daemon, kaya wala ring protocol version coupling;
- Maaari pa ring basahin ang status kahit dead ang daemon o bago pa ang network recovery;
- Ang snapshot size ay may fixed na limit, ang path table ay hanggang 32 lang entry, hindi lumalaki nang linear kasama ang bilang ng path.

Nakaka-divide sa tatlong bahagi ang output: ang `daemon` ay naglilista ng listening ports, session count, at idle exit policy; ang `client` ay naglilista ng peer, session duration, phase, rtt/packet loss, cumulative send/receive at path count; ang `paths` ay bawat slot, naglilista ng lane type, status, rtt, packet loss, window, in-flight, cumulative send/receive at local/remote address. Sa terminal, kulay-kulay ang status; sa non-terminal o `--json`, plain text o JSON ang output.

### Pagpapagana sa Mahinang Network

Ang recovery ay default na naka-on, walang kailangan i-configure. Kapag tahimik ang client na 600 ms, ituturing na nawala ang koneksyon, ayon sa susunod na pagkakasunod na ma-recover:

1. I-ulit ang hole-punching gamit ang huling known candidate address (UDP, 2.5 second budget);
2. Sabay-sabay na direktang i-connect sa peer na shared TCP port, ang unang matagumpay na mananalo;
3. Kapag parehong nabigo, ulitin ang SSH bootstrapping: i-launch ang remote `--serve-session`, i-swap ang pinakabagong hole-punching profile ng magkabilang side, i-punch ang server papunta sa bagong address ng client, at i-hot-add ang bagong link sa parehong mpath session (walang palitan sa uuid, nananatili ang remote PTY at stream state).

Ang batayan ng loss of connection ay ang mga packet na tinatanggap ng client. Upang maiwasan ang maling pagtuklas ng idle session, ang daemon ay bawat segundo ay piliting magpadala ng state sync (PTY) o 2-byte heartbeat (exec) habang idle, at agad na mag-reply sa bawat heartbeat ng client; lang sa totoong bi-directional silence pa lang ang magpapagana ng recovery. Ang hakbang 3 ay nakadepende sa karaniwang outbound TCP ng SSH para mag-negotiate ulit ng candidate address; ang `CreateSession` ng server para sa parehong uuid ay idempotent, i-punch lang ulit, hindi muling gagawa ng session. Ang total na budget ng isang recovery ay 60 segundo, kapag nabigo ay mag-backoff retry na 2/3/5/8/10 segundo.

Kapag nawala na ang server-side session (halimbawa, dumating na ang remote `--timeout` o na-restart ang daemon), ang re-bootstrap ay magpapakita ng bagong session, ang `conv_id` ng dating link na hindi na tumutugma, mababigo ang recovery; gamitin ang `bbb --restart user@host` para linisin at muling i-connect.

Diagnostic switches (huwag itakda sa normal na paggamit): `BBB_ROAM_TEST_SEC=<segundo>` ay piliting mag-recover sa segundo na iyon ng session; `BBB_ROAM_TEST_SSH_ONLY=1` ay lalampaan ang unang dalawang hakbang, SSH re-bootstrap lang ang gagamitin.

### Daemon at Seguridad

- Pagkatapos i-normalize ang socket directory, i-verify ang owner at `0700` permissions, ang socket mismo ay `0600`.
- Bago ang first packet, gamit ang `SO_PEERCRED` (Linux) / `getpeereid` (macOS) para i-intercept ang iba-UID client.
- Ang daemon ay tumatango lang ng stale socket na eksaktong tugma sa command line `--sock` at sarili nitong path, at ang peer ay lumabas na o hindi sumasagot.
- Sa Linux, gamit ang `pidfd_open` + `pidfd_send_signal`; sa ibang Unix, re-verify identity sa background, sinusolusyon ang PID reuse TOCTOU.
- Ang PTY input, exec stdin (Unix) at daemon output queue ay lahat ay may 4 MiB backpressure limit, upang maiwasan ang pag-block o pag-ubos ng buong system.

## Detalye ng Pagsusuri sa Pagganap

${ ./bench/detail.md }
