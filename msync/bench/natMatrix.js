#!/usr/bin/env -S bun
// Pairwise NAT punch matrix over the hosts declared in ~/.config/action/host.js.
//
// Every ordered pair runs a `msync push` probe twice: once with UDP hole
// punching and once with the `--tcp-only` simultaneous-open fallback. The
// harness performs a mandatory pre-run sweep and a `finally` post-run sweep
// that prints CLEAN_OK, so aborted runs never leave remote processes or
// /tmp/msync-bench-* directories behind.
import { existsSync } from 'fs'
import { homedir } from 'os'
import { resolve } from 'path'
import { pathToFileURL } from 'url'
import {
  CLEAN_WIPE,
  ERR_TIMEOUT,
  benchCleanAll,
  fileSha256,
  hostMust,
  hostProcKill,
  hostRun,
  scpSend,
  serveStart,
  serveStop,
  shaAssert,
  shQuote
} from './hostExec.js'

const REPO_ROOT = resolve(import.meta.dirname, '../..'),
  HOST_REG_PATH = resolve(homedir(), '.config/action/host.js'),
  WORK_ROOT = '/tmp/msync-bench-nat',
  UDP_PORT = 60100,
  UDP_PORTS = 4,
  CC_MODE = 'highspeed',
  RUN_TIMEOUT_MS = 90000,
  BIN_TIMEOUT_MS = 180000,
  ERR_CONF = 3,
  WIN_ID = new Set(['winyx', 'warm']),
  argGet = (name) => {
    const idx = Bun.argv.indexOf(name)
    return idx >= 0 ? (Bun.argv[idx + 1] ?? '') : ''
  },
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
        by_id.set(id, {
          id,
          ssh: id === 'local' ? '' : id,
          target,
          pin: meta.pin ?? ''
        })
      }
    }
    return [...by_id.values()]
  },
  hostPick = async () => {
    const all_li = await hostRegistryLoad(),
      only = argGet('--hosts'),
      by_id = new Map(all_li.map((host) => [host.id, host]))
    if (!only) {
      const li = all_li.filter((host) => host.ssh && host.id !== 'local')
      if (li.length < 2) {
        throw [ERR_CONF, 'need at least two SSH-reachable hosts in host.js']
      }
      return li
    }
    const li = only
      .split(',')
      .map((id) => id.trim())
      .filter(Boolean)
      .map((id) => {
        const host = by_id.get(id)
        if (!host) {
          throw [ERR_CONF, 'unknown host: ' + id]
        }
        return host
      })
    if (li.length < 2) {
      throw [ERR_CONF, 'need at least two hosts for a punch matrix']
    }
    return li
  },
  binBuild = async (host_li) => {
    const target_set = new Set(host_li.map((host) => host.target).filter(Boolean)),
      local = { id: 'local', ssh: '' }
    if (!target_set.size) {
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
    const dst = WORK_ROOT + '/bin/msync',
      [ready] = await hostRun(
        host,
        'test -x ' + shQuote(dst) + ' && ' + shQuote(dst) + ' --version >/dev/null 2>&1',
        15000
      )
    if (ready === 0) {
      return
    }
    const cand_li = bin_arg
        ? [bin_arg]
        : [
            ...(host.target ? [resolve(REPO_ROOT, 'target', host.target, 'release/msync')] : []),
            resolve(REPO_ROOT, 'target/release/msync')
          ],
      src = cand_li.find((path) => existsSync(path))
    if (!src) {
      throw [
        ERR_CONF,
        host.id,
        'no msync binary; pass --build or --bin <path> (' + cand_li.join(', ') + ')'
      ]
    }
    await hostMust(host, 'mkdir -p ' + shQuote(WORK_ROOT + '/bin'), 30000)
    await scpSend(src, host, dst + '.new', BIN_TIMEOUT_MS)
    await hostMust(
      host,
      'mv ' + shQuote(dst + '.new') + ' ' + shQuote(dst) + ' && chmod +x ' + shQuote(dst),
      30000
    )
    console.log('[deploy] ' + host.id + ' ready')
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
  punchProbe = async (src_host, dst_host, dst_ip, tcp_only) => {
    const tag = src_host.id + '_' + dst_host.id + (tcp_only ? '_tcp' : '_udp'),
      src_dir = WORK_ROOT + '/src/' + tag,
      dst_dir = WORK_ROOT + '/dst/' + tag,
      src_file = src_dir + '/probe.bin',
      label = 'punch ' + tag,
      cmd =
        shQuote(WORK_ROOT + '/bin/msync') +
        ' push ' +
        shQuote(src_file) +
        ' ' +
        shQuote(dst_ip + ':' + UDP_PORT) +
        ' --ports ' +
        UDP_PORTS +
        ' --cc ' +
        CC_MODE +
        ' --no-gitignore --json' +
        (tcp_only ? ' --tcp-only' : '')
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
    await hostMust(
      dst_host,
      'rm -rf ' + shQuote(dst_dir) + ' && mkdir -p ' + shQuote(dst_dir),
      30000
    )
    await serveStart(dst_host, WORK_ROOT, dst_dir, UDP_PORT, UDP_PORTS, CC_MODE, CLEAN_WIPE)
    const t0 = performance.now()
    try {
      const out = await hostMust(src_host, cmd, RUN_TIMEOUT_MS),
        wall_ms = Math.round(performance.now() - t0),
        tele = jsonLastParse(out),
        src_sha = await fileSha256(src_host, src_file),
        dst_sha = await fileSha256(dst_host, dst_dir + '/probe.bin')
      shaAssert(label, src_sha, dst_sha)
      return {
        ok: true,
        wall_ms,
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
      // Reclaim the probe process and the one-shot server on every path.
      await hostProcKill(src_host, '[m]sync push.*' + dst_ip + ':' + UDP_PORT)
      await serveStop(dst_host, WORK_ROOT)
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
    if (do_build) {
      await binBuild(host_li)
    }
    try {
      // Mandatory pre-run sweep before any remote process is started.
      await benchCleanAll(host_li, WORK_ROOT)
      for (const host of host_li) {
        await binEnsure(host, bin_arg)
      }
      const ip_of = {}
      for (const host of host_li) {
        ip_of[host.id] = await hostIpGet(host)
      }
      const row_li = []
      for (let i = 0; i < host_li.length; i += 1) {
        for (let j = i + 1; j < host_li.length; j += 1) {
          const pair_li = [
            [host_li[i], host_li[j]],
            [host_li[j], host_li[i]]
          ]
          for (const [src, dst] of pair_li) {
            const udp = udp_only ? null : await punchProbe(src, dst, ip_of[dst.id], false),
              tcp = tcp_only ? null : await punchProbe(src, dst, ip_of[dst.id], true)
            row_li.push({ pair: src.id + '->' + dst.id, udp, tcp })
            console.log(
              '[punch] ' + src.id + '->' + dst.id + ' udp=' + cellFmt(udp) + ' tcp=' + cellFmt(tcp)
            )
          }
        }
      }
      matrixPrint(row_li)
      return row_li
    } finally {
      // Post-run sweep (success, failure or timeout) prints CLEAN_OK per host.
      await benchCleanAll(host_li, WORK_ROOT)
    }
  }

if (import.meta.main) {
  await natMatrix()
}

export default natMatrix
