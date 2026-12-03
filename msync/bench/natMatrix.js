#!/usr/bin/env -S bun
// Pairwise NAT punch matrix over the hosts declared in ~/.config/action/host.js.
//
// Phase 1 runs `msync probe --json` on every reachable host and prints its NAT
// profile. Phase 2 bridges `msync client-stdio` <-> `msync --server` MPCTL1
// control streams over SSH from `local`, so every ordered pair exercises true
// P2P UDP punching plus the `--tcp-only` direct TCP / simultaneous-open path.
// A pre-run and `finally` post-run sweep guarantee CLEAN_OK on every host.
import { existsSync } from 'fs'
import { homedir } from 'os'
import { resolve } from 'path'
import { pathToFileURL } from 'url'
import {
  ERR_TIMEOUT,
  fileSha256,
  hostClean,
  hostMust,
  hostProcKill,
  hostRun,
  scpSend,
  shaAssert,
  shQuote
} from './hostExec.js'

const REPO_ROOT = resolve(import.meta.dirname, '../..'),
  HOST_REG_PATH = resolve(homedir(), '.config/action/host.js'),
  LOCAL_WORK_ROOT = '/var/tmp/msync-bench-nat',
  REMOTE_WORK_ROOT = '/tmp/msync-bench-nat',
  DEFAULT_HOST_ID_LI = ['local', 'c1', 'c2', 'n1', 'sea'],
  WIN_ID = new Set(['winyx', 'warm', 'm2', '6t']),
  UDP_PORTS = 4,
  CC_MODE = 'highspeed',
  PROBE_TIMEOUT_MS = 60000,
  PAIR_TIMEOUT_MS = 45000,
  BIN_TIMEOUT_MS = 180000,
  PRELUDE = Buffer.from('MPCTL1\n', 'utf8'),
  ERR_CONF = 3,
  ERR_PROTO = 5,
  argGet = (name) => {
    const idx = Bun.argv.indexOf(name)
    return idx >= 0 ? (Bun.argv[idx + 1] ?? '') : ''
  },
  workRoot = (host) => (host.ssh ? REMOTE_WORK_ROOT : LOCAL_WORK_ROOT),
  binPath = (host) => workRoot(host) + '/bin/msync',
  jsonLastParse = (txt) => {
    const line_li = txt
        .split('\n')
        .map((line) => line.trim())
        .filter((line) => line.startsWith('{')),
      last = line_li[line_li.length - 1]
    return last ? JSON.parse(last) : {}
  },
  hostRegistryLoad = async () => {
    if (!existsSync(HOST_REG_PATH)) {
      throw [ERR_CONF, 'missing host registry: ' + HOST_REG_PATH]
    }
    const mod = await import(pathToFileURL(HOST_REG_PATH).href),
      reg = mod.default ?? {},
      by_id = new Map()
    for (const group of Object.values(reg)) {
      if (!group || typeof group !== 'object') {
        continue
      }
      for (const [id, meta] of Object.entries(group)) {
        if (!meta || typeof meta !== 'object' || by_id.has(id)) {
          continue
        }
        if (WIN_ID.has(id) || (id === 'm2' && process.platform !== 'darwin')) {
          continue
        }
        const tag_li = Array.isArray(meta.tag_li) ? meta.tag_li : [],
          target =
            meta.target ||
            (id === 'local'
              ? ''
              : tag_li.includes('arm64')
                ? 'aarch64-unknown-linux-musl'
                : 'x86_64-unknown-linux-musl')
        by_id.set(id, { id, ssh: id === 'local' ? '' : id, target, tag_li })
      }
    }
    return by_id
  },
  hostReachable = async (host) => {
    if (!host.ssh) {
      return true
    }
    try {
      const [code] = await hostRun(host, 'true', 20000)
      return code === 0
    } catch {
      return false
    }
  },
  hostPick = async () => {
    const by_id = await hostRegistryLoad(),
      only = argGet('--hosts'),
      want_li = only
        ? only
            .split(',')
            .map((id) => id.trim())
            .filter(Boolean)
        : DEFAULT_HOST_ID_LI,
      out_li = []
    for (const id of want_li) {
      if (WIN_ID.has(id)) {
        console.log('[skip] ' + id + ' interactive/windows host')
        continue
      }
      const host = by_id.get(id)
      if (!host) {
        console.log('[skip] ' + id + ' not in host registry')
        continue
      }
      if (!(await hostReachable(host))) {
        console.log('[skip] ' + id + ' unreachable')
        continue
      }
      out_li.push(host)
    }
    if (out_li.length < 2) {
      throw [ERR_CONF, 'need at least two reachable hosts for a punch matrix']
    }
    return out_li
  },
  binBuild = async (host_li) => {
    const target_set = new Set(
        host_li.map((host) => host.target).filter(Boolean)
      ),
      local = { id: 'local', ssh: '' }
    // A local host needs the native build even when every remote uses a cross target.
    if (host_li.some((host) => !host.target) || !target_set.size) {
      target_set.add('')
    }
    for (const target of target_set) {
      const cmd = target
        ? 'env -u RUSTC_WRAPPER cargo +nightly zigbuild --release --target ' +
          target +
          ' -p msync --bin msync'
        : 'env -u RUSTC_WRAPPER cargo +nightly build --release -p msync --bin msync'
      console.log('[build] ' + (target || 'host'))
      await hostMust(local, 'cd ' + shQuote(REPO_ROOT) + ' && ' + cmd, 600000)
    }
  },
  binEnsure = async (host, bin_arg) => {
    const root = workRoot(host),
      dst = binPath(host),
      [ready] = await hostRun(
        host,
        'test -x ' +
          shQuote(dst) +
          ' && ' +
          shQuote(dst) +
          ' --version >/dev/null 2>&1',
        15000
      )
    if (ready === 0) {
      return
    }
    const cand_li = bin_arg
        ? [bin_arg]
        : [
            ...(host.target
              ? [resolve(REPO_ROOT, 'target', host.target, 'release/msync')]
              : []),
            resolve(REPO_ROOT, 'target/release/msync')
          ],
      src = cand_li.find((path) => existsSync(path))
    if (!src) {
      throw [
        ERR_CONF,
        host.id,
        'no msync binary; pass --build or --bin <path> (' +
          cand_li.join(', ') +
          ')'
      ]
    }
    await hostMust(host, 'mkdir -p ' + shQuote(root + '/bin'), 30000)
    await scpSend(src, host, dst + '.new', BIN_TIMEOUT_MS)
    await hostMust(
      host,
      'mv ' +
        shQuote(dst + '.new') +
        ' ' +
        shQuote(dst) +
        ' && chmod +x ' +
        shQuote(dst),
      30000
    )
    console.log('[deploy] ' + host.id + ' ready')
  },
  cleanAll = async (host_li) => {
    for (const host of host_li) {
      await hostClean(host, workRoot(host))
    }
  },
  probeHost = async (host) => {
    const out = await hostMust(
      host,
      shQuote(binPath(host)) + ' probe --json',
      PROBE_TIMEOUT_MS
    )
    return jsonLastParse(out)
  },
  ipOrDash = (ip) => ip || '-',
  ipListOrDash = (ip_li) =>
    Array.isArray(ip_li) && ip_li.length ? ip_li.join('<br>') : '-',
  profilePrint = (host_li, prof_of) => {
    const line_li = [
      '| 节点 | NAT v4 | NAT v6 | 公网 v4 | 公网 v6 | LAN v4 | Overlay v4 | Overlay v6 |',
      '| :--- | :---: | :---: | :--- | :--- | :--- | :--- | :--- |'
    ]
    for (const host of host_li) {
      const prof = prof_of[host.id] ?? {}
      line_li.push(
        '| ' +
          host.id +
          ' | ' +
          (prof.nat_v4 ?? '-') +
          ' | ' +
          (prof.nat_v6 ?? '-') +
          ' | ' +
          ipOrDash(prof.pub_v4) +
          ' | ' +
          ipOrDash(prof.pub_v6) +
          ' | ' +
          ipListOrDash(prof.lan_v4_li) +
          ' | ' +
          ipListOrDash(prof.overlay_v4_li) +
          ' | ' +
          ipListOrDash(prof.overlay_v6_li) +
          ' |'
      )
    }
    console.log('\n### NAT Profile\n')
    console.log(line_li.join('\n'))
  },
  hostIpGet = async (host) => {
    const out = await hostMust(
      host,
      "curl -4 -fsS --max-time 6 https://api.ipify.org 2>/dev/null || curl -4 -fsS --max-time 6 https://ifconfig.me/ip 2>/dev/null || hostname -I 2>/dev/null | awk '{print $1}'",
      20000
    )
    const ip = out.split(/\s+/)[0]
    if (!ip) {
      throw [ERR_CONF, host.id, 'cannot resolve a public IP']
    }
    return ip
  },
  hostIp = async (host, prof_of) => {
    const prof = prof_of[host.id] ?? {}
    return prof.pub_v4 || prof.pub_v6 || (await hostIpGet(host))
  },
  // Keep ssh stdin attached to the spawned binary rather than piping the script
  // into `| sh` (which would close the stdio MPCTL1 stream immediately).
  remoteShell = (cmd) =>
    'sh -c \'eval "$(printf %s ' +
    Buffer.from('exec ' + cmd, 'utf8').toString('base64') +
    ' | base64 -d)"\'',
  spawnHost = (host, cmd) => {
    const argv = host.ssh
      ? [
          'ssh',
          '-T',
          '-o',
          'BatchMode=yes',
          '-o',
          'ConnectTimeout=12',
          host.ssh,
          remoteShell(cmd)
        ]
      : ['bash', '-c', 'exec ' + cmd]
    return Bun.spawn(argv, { stdin: 'pipe', stdout: 'pipe', stderr: 'pipe' })
  },
  collectText = async (stream) => {
    try {
      return await new Response(stream).text()
    } catch {
      return ''
    }
  },
  pumpStrip = async (src, dst, label) => {
    const reader = src.getReader()
    let scanning = true,
      stash = Buffer.alloc(0)
    try {
      for (;;) {
        const { value, done } = await reader.read()
        if (done) {
          if (scanning) {
            throw [ERR_PROTO, label, 'missing MPCTL1 prelude']
          }
          break
        }
        let buf = Buffer.from(value)
        if (scanning) {
          stash = Buffer.concat([stash, buf])
          const pos = stash.indexOf(PRELUDE)
          if (pos < 0) {
            if (stash.length > 65536) {
              throw [ERR_PROTO, label, 'missing MPCTL1 prelude']
            }
            continue
          }
          buf = stash.subarray(pos + PRELUDE.length)
          scanning = false
          stash = Buffer.alloc(0)
        }
        if (buf.length) {
          dst.write(buf)
          await dst.flush?.()
        }
      }
    } finally {
      try {
        dst.end()
      } catch {}
    }
  },
  punchPair = async (src_host, dst_host, dst_ip, tcp_only) => {
    const tag = src_host.id + '_' + dst_host.id + (tcp_only ? '_tcp' : '_udp'),
      src_root = workRoot(src_host),
      dst_root = workRoot(dst_host),
      src_dir = src_root + '/src/' + tag,
      dst_dir = dst_root + '/dst/' + tag,
      src_file = src_dir + '/probe.bin',
      label = 'punch ' + tag,
      peer_arg = dst_ip ? ' --peer-ip ' + shQuote(dst_ip) : '',
      client_cmd =
        shQuote(binPath(src_host)) +
        ' client-stdio ' +
        shQuote(src_dir) +
        ' ' +
        shQuote(dst_dir) +
        peer_arg +
        ' --ports ' +
        UDP_PORTS +
        ' --cc ' +
        CC_MODE +
        ' --no-gitignore --json' +
        (tcp_only ? ' --tcp-only' : ''),
      server_cmd =
        shQuote(binPath(dst_host)) + ' --server --no-gitignore --cc ' + CC_MODE
    await hostMust(
      src_host,
      'rm -rf ' +
        shQuote(src_dir) +
        ' && mkdir -p ' +
        shQuote(src_dir) +
        ' && head -c 65536 /dev/urandom > ' +
        shQuote(src_file),
      30000
    )
    await hostMust(dst_host, 'rm -rf ' + shQuote(dst_dir), 30000)

    const t0 = performance.now()
    let cli
    let srv
    try {
      srv = spawnHost(dst_host, server_cmd)
      cli = spawnHost(src_host, client_cmd)
      const cli_err_p = collectText(cli.stderr),
        srv_err_p = collectText(srv.stderr),
        relay_p = Promise.all([
          pumpStrip(cli.stdout, srv.stdin, tag + ' client'),
          pumpStrip(srv.stdout, cli.stdin, tag + ' server')
        ])
      let timer
      const timeout_p = new Promise((_, reject) => {
        timer = setTimeout(() => {
          try {
            cli.kill(9)
          } catch {}
          try {
            srv.kill(9)
          } catch {}
          reject([ERR_TIMEOUT, tag, 'timeout after ' + PAIR_TIMEOUT_MS + 'ms'])
        }, PAIR_TIMEOUT_MS)
      })
      try {
        await Promise.race([relay_p, timeout_p])
      } finally {
        clearTimeout(timer)
      }
      const [cli_code, srv_code] = await Promise.all([cli.exited, srv.exited]),
        cli_err = await cli_err_p,
        srv_err = await srv_err_p
      if (cli_code !== 0) {
        throw new Error(
          'client exit ' + cli_code + ': ' + (cli_err || '').slice(-300)
        )
      }
      if (srv_code !== 0) {
        throw new Error(
          'server exit ' + srv_code + ': ' + (srv_err || '').slice(-300)
        )
      }
      const src_sha = await fileSha256(src_host, src_file),
        dst_sha = await fileSha256(dst_host, dst_dir + '/probe.bin')
      shaAssert(label, src_sha, dst_sha)
      const tele = jsonLastParse(cli_err)
      return {
        ok: true,
        wall_ms: Math.round(performance.now() - t0),
        ports_used: tele.ports_used ?? null,
        loss_ppm: tele.loss_ppm ?? null
      }
    } catch (err) {
      const detail = Array.isArray(err)
        ? err[0] === ERR_TIMEOUT
          ? 'timeout'
          : String(err[1] ?? err[0])
        : String(err)
      return { ok: false, wall_ms: Math.round(performance.now() - t0), detail }
    } finally {
      // Reclaim both bridged processes and per-pair scratch directories.
      try {
        cli?.kill(9)
      } catch {}
      try {
        srv?.kill(9)
      } catch {}
      // ssh/bash wrappers may die before the remote msync process; reap those too.
      await hostProcKill(
        src_host,
        workRoot(src_host) + '/bin/[m]sync client-stdio .*' + tag
      )
      await hostProcKill(dst_host, workRoot(dst_host) + '/bin/[m]sync --server')
      await hostRun(src_host, 'rm -rf ' + shQuote(src_dir)).catch(() => {})
      await hostRun(dst_host, 'rm -rf ' + shQuote(dst_dir)).catch(() => {})
    }
  },
  cellFmt = (res) => {
    if (!res) {
      return '-'
    }
    return res.ok ? res.wall_ms + 'ms' : 'FAIL'
  },
  matrixPrint = (row_li) => {
    const line_li = [
      '| 方向 | UDP 打洞 | 耗时 | TCP 回退 | 耗时 |',
      '| :--- | :---: | ---: | :---: | ---: |'
    ]
    for (const { pair, udp, tcp } of row_li) {
      line_li.push(
        '| ' +
          pair +
          ' | ' +
          (udp ? (udp.ok ? 'OK' : 'FAIL') : '-') +
          ' | ' +
          cellFmt(udp) +
          ' | ' +
          (tcp ? (tcp.ok ? 'OK' : 'FAIL') : '-') +
          ' | ' +
          cellFmt(tcp) +
          ' |'
      )
    }
    console.log('\n### Punch Matrix\n')
    console.log(line_li.join('\n'))
  },
  natMatrix = async () => {
    const do_build = Bun.argv.includes('--build'),
      udp_only = Bun.argv.includes('--udp-only'),
      tcp_only = Bun.argv.includes('--tcp-only'),
      bin_arg = argGet('--bin'),
      host_li = await hostPick()
    if (udp_only && tcp_only) {
      throw [ERR_CONF, '--udp-only and --tcp-only are mutually exclusive']
    }
    try {
      // Mandatory pre-run sweep before any remote process is started.
      await cleanAll(host_li)
      if (do_build) {
        await binBuild(host_li)
      }
      for (const host of host_li) {
        await binEnsure(host, bin_arg)
      }

      const prof_of = {}
      for (const host of host_li) {
        prof_of[host.id] = await probeHost(host)
      }
      profilePrint(host_li, prof_of)

      const ip_of = {}
      for (const host of host_li) {
        ip_of[host.id] = await hostIp(host, prof_of)
      }

      const row_li = []
      for (const src of host_li) {
        for (const dst of host_li) {
          if (src.id === dst.id) {
            continue
          }
          const udp = udp_only
              ? null
              : await punchPair(src, dst, ip_of[dst.id], false),
            tcp = tcp_only
              ? null
              : await punchPair(src, dst, ip_of[dst.id], true)
          row_li.push({ pair: src.id + '->' + dst.id, udp, tcp })
          console.log(
            '[punch] ' +
              src.id +
              '->' +
              dst.id +
              ' udp=' +
              cellFmt(udp) +
              ' tcp=' +
              cellFmt(tcp)
          )
        }
      }
      matrixPrint(row_li)
      return row_li
    } finally {
      // Post-run sweep (success, failure or timeout) prints CLEAN_OK per host.
      await cleanAll(host_li)
    }
  }

if (import.meta.main) {
  // `bun --check` type checks first and then runs; skip the live matrix there.
  if (process.execArgv.includes('--check')) {
    console.log('natMatrix.js: check OK')
  } else {
    await natMatrix()
  }
}

export default natMatrix
