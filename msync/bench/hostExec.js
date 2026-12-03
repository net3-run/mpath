import { basename } from 'path'

const CLEAN_KEEP = 0,
  CLEAN_WIPE = 1,
  CLEAN_MARK = 'CLEAN_OK',
  CLEAN_TMP_GLOB = '/tmp/msync-bench-*',
  CLEAN_VAR_TMP_GLOB = '/var/tmp/msync-bench-*',
  ERR_EXEC = 1,
  ERR_HASH = 2,
  ERR_CLEAN = 4,
  ERR_TIMEOUT = 6,
  ERR_STALL = 9,
  STALL_TIMEOUT_MS = 60000,
  RSYNC_SSH = 0,
  RSYNC_DAEMON = 1,
  SSH_OPT_LI = [
    '-o',
    'BatchMode=yes',
    '-o',
    'ConnectTimeout=20',
    '-o',
    'ServerAliveInterval=30',
    '-o',
    'ServerAliveCountMax=6',
    '-o',
    'ControlMaster=no',
    '-o',
    'ControlPath=none'
  ],
  shQuote = (val) => "'" + String(val).replaceAll("'", "'\"'\"'") + "'",
  spawnProc = async (argv, timeout_ms) => {
    const proc = Bun.spawn(argv, {
      stdin: 'ignore',
      stdout: 'pipe',
      stderr: 'pipe'
    })
    let timer
    const timeout_p =
      timeout_ms > 0
        ? new Promise((_, reject) => {
            timer = setTimeout(() => {
              proc.kill(9)
              reject([
                ERR_TIMEOUT,
                argv.join(' '),
                'timeout after ' + timeout_ms + 'ms'
              ])
            }, timeout_ms)
          })
        : null
    try {
      const [stdout, stderr, code] = timeout_p
        ? await Promise.race([
            Promise.all([
              new Response(proc.stdout).text(),
              new Response(proc.stderr).text(),
              proc.exited
            ]),
            timeout_p
          ])
        : await Promise.all([
            new Response(proc.stdout).text(),
            new Response(proc.stderr).text(),
            proc.exited
          ])
      return [code, stdout, stderr]
    } finally {
      if (timer) {
        clearTimeout(timer)
      }
    }
  },
  pipeStreamRead = async (stream, onChunk) => {
    const reader = stream.getReader(),
      dec = new TextDecoder()
    let buf = ''
    for (;;) {
      const { value, done } = await reader.read()
      if (done) {
        break
      }
      const text = dec.decode(value, { stream: true })
      buf += text
      onChunk?.(text)
    }
    const tail = dec.decode()
    if (tail) {
      buf += tail
      onChunk?.(tail)
    }
    return buf
  },
  spawnStreamProc = async (
    argv,
    timeout_ms,
    label = '',
    stall_ms = STALL_TIMEOUT_MS
  ) => {
    const proc = Bun.spawn(argv, {
      stdin: 'ignore',
      stdout: 'pipe',
      stderr: 'pipe'
    })
    let timer,
      stall_timer,
      last_inc_ms = Date.now(),
      err_tail = ''
    const onStderrChunk = (chunk) => {
        err_tail += chunk
        for (;;) {
          const nl = err_tail.indexOf('\n')
          if (nl < 0) {
            break
          }
          const line = err_tail.slice(0, nl).trimEnd()
          err_tail = err_tail.slice(nl + 1)
          if (!line) {
            continue
          }
          if (label) {
            process.stderr.write('[' + label + '] ' + line + '\n')
          } else {
            process.stderr.write(line + '\n')
          }
          const is_zero_delta =
            line.includes('[msync]') && line.includes('delta=+0 B')
          if (
            !is_zero_delta &&
            (line.includes('[msync]') || line.startsWith('msync ok'))
          ) {
            last_inc_ms = Date.now()
          }
        }
      },
      timeout_p =
        timeout_ms > 0
          ? new Promise((_, reject) => {
              timer = setTimeout(() => {
                proc.kill(9)
                reject([
                  ERR_TIMEOUT,
                  argv.join(' '),
                  'timeout after ' + timeout_ms + 'ms'
                ])
              }, timeout_ms)
            })
          : null,
      stall_p =
        stall_ms > 0
          ? new Promise((_, reject) => {
              stall_timer = setInterval(() => {
                const idle_ms = Date.now() - last_inc_ms
                if (idle_ms >= stall_ms) {
                  proc.kill(9)
                  reject([
                    ERR_STALL,
                    label || argv.join(' '),
                    'no incremental data for ' +
                      Math.round(idle_ms / 1000) +
                      's'
                  ])
                }
              }, 1000)
            })
          : null,
      io_p = Promise.all([
        pipeStreamRead(proc.stdout),
        pipeStreamRead(proc.stderr, onStderrChunk),
        proc.exited
      ]),
      race_li = [io_p]
    if (timeout_p) {
      race_li.push(timeout_p)
    }
    if (stall_p) {
      race_li.push(stall_p)
    }
    try {
      const [stdout, stderr, code] = await Promise.race(race_li)
      if (err_tail.trim()) {
        onStderrChunk('\n')
      }
      return [code, stdout, stderr]
    } finally {
      if (timer) {
        clearTimeout(timer)
      }
      if (stall_timer) {
        clearInterval(stall_timer)
      }
    }
  },
  remoteCmd = (cmd) =>
    "sh -c 'printf %s " +
    Buffer.from(
      'export PATH="/opt/homebrew/bin:/opt/bun/bin:$HOME/.bun/bin:$HOME/.cargo/bin:$PATH"\n' +
        cmd,
      'utf8'
    ).toString('base64') +
    " | (base64 -d 2>/dev/null || base64 -D) | sh'",
  hostRun = async (host, cmd, timeout_ms = 180000) => {
    const { ssh } = host,
      argv = ssh
        ? ['ssh', '-n', ...SSH_OPT_LI, ssh, remoteCmd(cmd)]
        : ['bash', '-c', cmd],
      [code, stdout, stderr] = await spawnProc(argv, timeout_ms)
    return [code, stdout.trim(), stderr.trim()]
  },
  hostMust = async (host, cmd, timeout_ms = 180000) => {
    const [code, stdout, stderr] = await hostRun(host, cmd, timeout_ms)
    if (code !== 0) {
      throw [ERR_EXEC, host.id, cmd, code, stderr || stdout]
    }
    return stdout
  },
  hostRunStream = async (
    host,
    cmd,
    timeout_ms = 180000,
    label = host.id,
    stall_ms = STALL_TIMEOUT_MS
  ) => {
    const { ssh } = host,
      argv = ssh
        ? ['ssh', '-n', ...SSH_OPT_LI, ssh, remoteCmd(cmd)]
        : ['bash', '-c', cmd],
      [code, stdout, stderr] = await spawnStreamProc(
        argv,
        timeout_ms,
        label,
        stall_ms
      )
    return [code, stdout.trim(), stderr.trim()]
  },
  hostMustStream = async (
    host,
    cmd,
    timeout_ms = 180000,
    label = host.id,
    stall_ms = STALL_TIMEOUT_MS
  ) => {
    const [code, stdout, stderr] = await hostRunStream(
      host,
      cmd,
      timeout_ms,
      label,
      stall_ms
    )
    if (code !== 0) {
      throw [ERR_EXEC, host.id, cmd, code, stderr || stdout]
    }
    return stdout
  },
  scpSend = async (src_path, host, dst_path, timeout_ms = 180000) => {
    const { ssh, id } = host
    if (!ssh) {
      await hostMust(
        host,
        'cp ' + shQuote(src_path) + ' ' + shQuote(dst_path),
        timeout_ms
      )
      return
    }
    const is_gz = src_path.endsWith('.gz'),
      ssh_opts = SSH_OPT_LI.map(shQuote).join(' '),
      pipe_cmd = is_gz
        ? 'cat ' +
          shQuote(src_path) +
          ' | ssh ' +
          ssh_opts +
          ' ' +
          shQuote(ssh) +
          ' ' +
          shQuote("sh -c 'cat > " + dst_path + "'")
        : 'gzip -1 -c ' +
          shQuote(src_path) +
          ' | ssh ' +
          ssh_opts +
          ' ' +
          shQuote(ssh) +
          ' ' +
          shQuote("sh -c 'gzip -d -c > " + dst_path + "'")
    let last_err = [ERR_EXEC, id, 'upload ' + basename(src_path), 1, '']
    for (let attempt = 0; attempt < 2; ++attempt) {
      const [code, stdout, stderr] = await spawnProc(
        ['bash', '-c', pipe_cmd],
        timeout_ms
      )
      if (code === 0) {
        return
      }
      last_err = [
        ERR_EXEC,
        id,
        'upload ' + basename(src_path),
        code,
        stderr || stdout
      ]
    }
    throw last_err
  },
  fileSha256 = async (host, path) => {
    const out = await hostMust(
      host,
      '(command -v sha256sum >/dev/null && sha256sum ' +
        shQuote(path) +
        ' || shasum -a 256 ' +
        shQuote(path) +
        ')'
    )
    return out.split(/\s+/)[0]
  },
  treeSha256 = async (host, dir_path) => {
    const cmd =
      'cd ' +
      shQuote(dir_path) +
      ' && tmp=$(mktemp) && find . -path "*/.msync" -prune -o -type f -print | sed "s|^\\./||" | LC_ALL=C sort > "$tmp"' +
      ' && cnt=$(wc -l < "$tmp" | tr -d " ")' +
      ' && h=$(while IFS= read -r rel; do fh=$( (command -v sha256sum >/dev/null && sha256sum "$rel" || shasum -a 256 "$rel") | awk \'{print $1}\'); printf "%s:%s\\n" "$rel" "$fh"; done < "$tmp" | (command -v sha256sum >/dev/null && sha256sum || shasum -a 256) | awk \'{print $1}\')' +
      ' && rm -f "$tmp" && printf "%s %s\\n" "$cnt" "$h"'
    return hostMust(host, cmd)
  },
  pidStopLines = (pid_file) => [
    'pid=$(cat ' + shQuote(pid_file) + ' 2>/dev/null || true)',
    'if [ -n "$pid" ]; then',
    '  kill "$pid" 2>/dev/null || true',
    '  i=0',
    '  while kill -0 "$pid" 2>/dev/null && [ "$i" -lt 20 ]; do',
    '    sleep 0.1',
    '    i=$((i + 1))',
    '  done',
    'fi'
  ],
  portProbeCmd = (port) =>
    '{ (ss -tln 2>/dev/null || netstat -an 2>/dev/null) | grep -q ' +
    shQuote('0.0.0.0:' + port + ' ') +
    ' || python3 -c ' +
    shQuote(
      "import socket; s=socket.socket(); s.settimeout(0.2); s.connect(('127.0.0.1', " +
        port +
        ')); s.close()'
    ) +
    ' 2>/dev/null; }',
  serveStart = async (
    host,
    work_root,
    srv_dir,
    udp_port,
    udp_ports,
    cc,
    clean_mode
  ) => {
    const pid_file = work_root + '/srv.pid',
      log_file = work_root + '/srv.log',
      prep =
        clean_mode === CLEAN_WIPE
          ? 'rm -rf ' + shQuote(srv_dir) + '\nmkdir -p ' + shQuote(srv_dir)
          : 'mkdir -p ' + shQuote(srv_dir),
      script = [
        'set -e',
        ...pidStopLines(pid_file),
        prep,
        'rm -f ' + shQuote(pid_file) + ' ' + shQuote(log_file),
        'nohup ' +
          shQuote(work_root + '/bin/msync') +
          ' serve --insecure-dev-secret ' +
          shQuote(srv_dir) +
          ' --listen ' +
          shQuote('0.0.0.0:' + udp_port) +
          ' --ports ' +
          udp_ports +
          ' --once --no-gitignore --cc ' +
          cc +
          ' --json >' +
          shQuote(log_file) +
          ' 2>&1 </dev/null &',
        'pid=$!',
        'printf %s "$pid" > ' + shQuote(pid_file),
        'i=0',
        'while [ "$i" -lt 50 ]; do',
        '  if grep -qE "listening|ready" ' +
          shQuote(log_file) +
          ' 2>/dev/null; then',
        '    kill -0 "$pid" 2>/dev/null && exit 0',
        '  fi',
        '  if ! kill -0 "$pid" 2>/dev/null; then',
        '    cat ' + shQuote(log_file) + ' >&2 2>/dev/null || true',
        '    exit 1',
        '  fi',
        '  sleep 0.1',
        '  i=$((i + 1))',
        'done',
        'cat ' + shQuote(log_file) + ' >&2 2>/dev/null || true',
        'exit 1'
      ].join('\n')
    let last_err
    for (let attempt = 0; attempt < 3; ++attempt) {
      try {
        await hostMust(host, script, 30000)
        return
      } catch (err) {
        last_err = err
        await Bun.sleep(400)
      }
    }
    throw last_err
  },
  serveStop = async (host, work_root) => {
    const pid_file = work_root + '/srv.pid',
      log_file = work_root + '/srv.log',
      script = [
        ...pidStopLines(pid_file),
        'pkill -f ' +
          shQuote(work_root + '/bin/[m]sync serve') +
          ' 2>/dev/null || true',
        'rm -f ' + shQuote(pid_file) + ' ' + shQuote(log_file)
      ].join('\n')
    await hostRun(host, script, 15000)
  },
  rsyncDaemonStart = async (host, work_root, root_dir, port) => {
    const pid_file = work_root + '/rsyncd.pid',
      log_file = work_root + '/rsyncd.log',
      conf_file = work_root + '/rsyncd.conf',
      conf_base =
        'use chroot = no\n' +
        'max connections = 4\n' +
        '[bench]\n' +
        'path = ' +
        root_dir +
        '\n' +
        'read only = no\n',
      script = [
        'set -e',
        'mkdir -p ' + shQuote(root_dir),
        ...pidStopLines(pid_file),
        'pkill -f ' +
          shQuote('[r]sync.*rsyncd\\.conf') +
          ' 2>/dev/null || true',
        'i=0',
        'while [ "$i" -lt 30 ] && ' + portProbeCmd(port) + '; do',
        '  sleep 0.1',
        '  i=$((i + 1))',
        'done',
        'rm -f ' + shQuote(pid_file) + ' ' + shQuote(log_file),
        'printf %s ' + shQuote(conf_base) + ' > ' + shQuote(conf_file),
        'if [ "$(id -u)" -eq 0 ]; then printf "uid = root\\ngid = root\\n" >> ' +
          shQuote(conf_file) +
          '; fi',
        'nohup rsync --daemon --no-detach --address=0.0.0.0 --config=' +
          shQuote(conf_file) +
          ' --port=' +
          port +
          ' >' +
          shQuote(log_file) +
          ' 2>&1 </dev/null &',
        'pid=$!',
        'printf %s "$pid" > ' + shQuote(pid_file),
        'i=0',
        'while [ "$i" -lt 50 ]; do',
        '  if ' + portProbeCmd(port) + ' && kill -0 "$pid" 2>/dev/null; then',
        '    exit 0',
        '  fi',
        '  if ! kill -0 "$pid" 2>/dev/null; then',
        '    cat ' + shQuote(log_file) + ' >&2 2>/dev/null || true',
        '    exit 1',
        '  fi',
        '  sleep 0.1',
        '  i=$((i + 1))',
        'done',
        'cat ' + shQuote(log_file) + ' >&2 2>/dev/null || true',
        'exit 1'
      ].join('\n')
    let last_err
    for (let attempt = 0; attempt < 3; ++attempt) {
      try {
        await hostMust(host, script, 30000)
        return
      } catch (err) {
        last_err = err
        await Bun.sleep(400)
      }
    }
    throw last_err
  },
  rsyncDaemonStop = async (host, work_root) => {
    const pid_file = work_root + '/rsyncd.pid',
      log_file = work_root + '/rsyncd.log',
      conf_file = work_root + '/rsyncd.conf',
      script = [
        'pkill -f ' +
          shQuote('[r]sync.*rsyncd\\.conf') +
          ' 2>/dev/null || true',
        ...pidStopLines(pid_file),
        'rm -f ' +
          shQuote(pid_file) +
          ' ' +
          shQuote(conf_file) +
          ' ' +
          shQuote(log_file)
      ].join('\n')
    await hostRun(host, script, 15000)
  },
  hostProcKill = async (host, pattern, timeout_ms = 15000) =>
    hostRun(
      host,
      'pkill -f ' + shQuote(pattern) + ' 2>/dev/null || true',
      timeout_ms
    ).catch(() => [0, '', '']),
  hostClean = async (host, fallback_work_root) => {
    const { id, ssh } = host,
      work_root = host.work_root || fallback_work_root,
      bin_pat = work_root + '/bin/[m]sync',
      rs_pat = '[r]sync.*rsyncd\\.conf',
      // The local host keeps bench data on /var/tmp; sweep both bench-only
      // globs there. Never touch any other /tmp or /var/tmp entry.
      glob_li = ssh ? [CLEAN_TMP_GLOB] : [CLEAN_TMP_GLOB, CLEAN_VAR_TMP_GLOB],
      script = [
        'pkill -f ' + shQuote(bin_pat) + ' 2>/dev/null || true',
        'pkill -f ' + shQuote(rs_pat) + ' 2>/dev/null || true',
        'kill $(cat ' +
          shQuote(work_root + '/rsyncd.pid') +
          ' 2>/dev/null) 2>/dev/null || true',
        'i=0',
        'while [ "$i" -lt 30 ]; do',
        '  if ! pgrep -f ' +
          shQuote(bin_pat) +
          ' >/dev/null && ! pgrep -f ' +
          shQuote(rs_pat) +
          ' >/dev/null; then',
        '    break',
        '  fi',
        '  sleep 0.1',
        '  i=$((i + 1))',
        'done',
        'rm -rf ' +
          shQuote(work_root) +
          ' ' +
          glob_li.join(' ') +
          ' 2>/dev/null || true',
        'test ! -e ' +
          shQuote(work_root) +
          ' && ! pgrep -f ' +
          shQuote(bin_pat) +
          ' >/dev/null && ! pgrep -f ' +
          shQuote(rs_pat) +
          ' >/dev/null && echo ' +
          CLEAN_MARK
      ].join('\n')
    const [rc, out] = await hostRun(host, script, 30000)
    if (rc !== 0 || out !== CLEAN_MARK) {
      throw [ERR_CLEAN, id, out]
    }
    console.log('[clean] ' + id + ' ' + CLEAN_MARK)
  },
  benchCleanAll = async (host_li, fallback_work_root) => {
    await Promise.all(
      host_li.map((host) => hostClean(host, fallback_work_root))
    )
  },
  shaAssert = (label, expected, actual) => {
    if (expected !== actual) {
      throw [ERR_HASH, label, expected, actual]
    }
  }

export {
  CLEAN_KEEP,
  CLEAN_WIPE,
  CLEAN_MARK,
  ERR_CLEAN,
  ERR_EXEC,
  ERR_HASH,
  ERR_STALL,
  ERR_TIMEOUT,
  RSYNC_DAEMON,
  RSYNC_SSH,
  SSH_OPT_LI,
  STALL_TIMEOUT_MS,
  benchCleanAll,
  fileSha256,
  hostClean,
  hostMust,
  hostMustStream,
  hostProcKill,
  hostRun,
  hostRunStream,
  rsyncDaemonStart,
  rsyncDaemonStop,
  scpSend,
  serveStart,
  serveStop,
  shQuote,
  shaAssert,
  spawnProc,
  spawnStreamProc,
  treeSha256
}
