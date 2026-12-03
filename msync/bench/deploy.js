#!/usr/bin/env -S bun
import { mkdirSync } from 'fs'
import { dirname, resolve } from 'path'
import confLoad from './confLoad.js'
import corpusEnsure from './corpusBuild.js'
import {
  CLEAN_KEEP,
  CLEAN_WIPE,
  SSH_OPT_LI,
  fileSha256,
  hostMust,
  hostMustStream,
  hostProcKill,
  hostRun,
  scpSend,
  serveStart,
  serveStop,
  shQuote,
  shaAssert,
  spawnProc,
  treeSha256
} from './hostExec.js'

const ERR_CONF = 3,
  ERR_SYNC = 7,
  BUILD_MODE_REMOTE = 'remote',
  DEPLOY_PAR = 2,
  gitTarSend = async (src_dir, host, dst_dir, timeout_ms) => {
    const ssh_opts = SSH_OPT_LI.map(shQuote).join(' '),
      cmd =
        'cd ' +
        shQuote(src_dir) +
        ' && git ls-files -z -co --exclude-standard' +
        " | grep -zv '^msync/bench/corpus'" +
        ' | tar --null -T - -cf - | zstd -q -T0 -c | ssh ' +
        ssh_opts +
        ' ' +
        shQuote(host.ssh) +
        ' ' +
        shQuote(
          'sh -c \'export PATH="/opt/homebrew/bin:$PATH"; rm -rf ' +
            dst_dir +
            ' && mkdir -p ' +
            dst_dir +
            ' && zstd -d -q -c | tar -C ' +
            dst_dir +
            " -xf -'"
        ),
      [code, stdout, stderr] = await spawnProc(['bash', '-c', cmd], timeout_ms)
    if (code !== 0) {
      throw [ERR_SYNC, host.id, 'tar-sync ' + src_dir, code, stderr || stdout]
    }
  },
  remoteBinBuild = async (host, repo_root, timeout_ms) => {
    const { id, ssh, bin_path, work_root } = host,
      hio_root = resolve(repo_root, '../../io/hio'),
      src_base = '/tmp/msync-bench-src',
      remote_mpath = src_base + '/net/mpath',
      remote_hio = src_base + '/io/hio',
      remote_bin = remote_mpath + '/target/release/msync',
      work_bin = work_root + '/bin/msync',
      ssh_opts = SSH_OPT_LI.map(shQuote).join(' ')
    console.log('[build-remote] ' + id)
    await gitTarSend(hio_root, host, remote_hio, timeout_ms)
    await gitTarSend(repo_root, host, remote_mpath, timeout_ms)
    await hostMust(
      host,
      'ulimit -n 4096 2>/dev/null || true; cd ' +
        shQuote(remote_mpath) +
        ' && CARGO_BUILD_RUSTC_WRAPPER="" env -u RUSTC_WRAPPER cargo +nightly build --release -p msync --bin msync -j 4',
      600000
    )
    // Copy straight to work_root/bin on the build host so bootstrapBin skips upload.
    await hostMust(
      host,
      'mkdir -p ' +
        shQuote(work_root + '/bin') +
        ' && cp ' +
        shQuote(remote_bin) +
        ' ' +
        shQuote(work_bin) +
        ' && chmod +x ' +
        shQuote(work_bin),
      60000
    )
    mkdirSync(dirname(bin_path), { recursive: true })
    const pull_cmd =
        'ssh ' +
        ssh_opts +
        ' ' +
        shQuote(ssh) +
        ' ' +
        shQuote('gzip -1 -c ' + remote_bin) +
        ' | gzip -d -c > ' +
        shQuote(bin_path) +
        ' && chmod +x ' +
        shQuote(bin_path),
      [code, stdout, stderr] = await spawnProc(
        ['bash', '-c', pull_cmd],
        timeout_ms
      )
    if (code !== 0) {
      throw [ERR_SYNC, id, 'pull-bin', code, stderr || stdout]
    }
  },
  binBuild = async (conf, host_li) => {
    const { host_map, repo_root, timeout_ms } = conf,
      local_host = host_map.local,
      local_target_set = new Set(
        host_li
          .filter((h) => h.build_mode !== BUILD_MODE_REMOTE)
          .map((h) => h.target)
      )
    for (const target of local_target_set) {
      const cmd = target
        ? 'TMPDIR=/var/tmp env -u RUSTC_WRAPPER cargo +nightly zigbuild --release --target ' +
          target +
          ' -p msync --bin msync'
        : 'TMPDIR=/var/tmp env -u RUSTC_WRAPPER cargo +nightly build --release -p msync --bin msync'
      console.log('[build] ' + (target || 'host'))
      await hostMust(
        local_host,
        'cd ' + shQuote(repo_root) + ' && ' + cmd,
        300000
      )
    }
    const remote_build_li = host_li.filter(
      (h) => h.build_mode === BUILD_MODE_REMOTE && h.ssh
    )
    for (const host of remote_build_li) {
      await remoteBinBuild(host, repo_root, timeout_ms)
    }
  },
  remoteFileShaQuiet = async (host, path) => {
    const [rc, out] = await hostRun(
      host,
      'test -f ' +
        shQuote(path) +
        ' && (command -v sha256sum >/dev/null && sha256sum ' +
        shQuote(path) +
        ' || shasum -a 256 ' +
        shQuote(path) +
        ')',
      120000
    )
    return rc === 0 ? out.split(/\s+/)[0] : ''
  },
  remoteTreeShaQuiet = async (host, dir_path) => {
    const [rc] = await hostRun(host, 'test -d ' + shQuote(dir_path), 60000)
    if (rc !== 0) {
      return ''
    }
    return treeSha256(host, dir_path).catch(() => '')
  },
  bootstrapBin = async (host, conf) => {
    const { host_map, timeout_ms } = conf,
      local_host = host_map.local,
      { id, bin_path, work_root } = host,
      bin_dst = work_root + '/bin/msync',
      [local_sha, remote_sha] = await Promise.all([
        fileSha256(local_host, bin_path),
        remoteFileShaQuiet(host, bin_dst)
      ])
    await hostMust(host, 'mkdir -p ' + shQuote(work_root + '/bin'), 60000)
    if (local_sha && remote_sha === local_sha) {
      await hostMust(host, 'chmod +x ' + shQuote(bin_dst), 30000)
      const ver = await hostMust(host, shQuote(bin_dst) + ' --version', 60000)
      console.log('[bin] ' + id + ' cached (' + ver + ')')
      return
    }
    await scpSend(bin_path, host, bin_dst + '.new', timeout_ms)
    await hostMust(
      host,
      'mv ' +
        shQuote(bin_dst + '.new') +
        ' ' +
        shQuote(bin_dst) +
        ' && chmod +x ' +
        shQuote(bin_dst),
      60000
    )
    const ver = await hostMust(host, shQuote(bin_dst) + ' --version', 60000)
    console.log('[bin] ' + id + ' ready (' + ver + ')')
  },
  tarFallbackDeploy = async (host, bundle_path, timeout_ms) => {
    const { work_root } = host,
      remote_bundle = work_root + '/corpus.tar.gz',
      xfer_ms = Math.max(timeout_ms, 600000)
    await scpSend(bundle_path, host, remote_bundle, xfer_ms)
    await hostMust(
      host,
      'rm -rf ' +
        shQuote(work_root + '/corpus') +
        ' && tar -C ' +
        shQuote(work_root) +
        ' -xzf ' +
        shQuote(remote_bundle) +
        ' && rm -f ' +
        shQuote(remote_bundle),
      xfer_ms
    )
  },
  corpusSeedPush = async (local_host, seed_host, conf, corpus) => {
    const { udp_port, udp_ports, cc_default, timeout_ms } = conf,
      { corpus_dir, bundle_path, corpus_sha } = corpus,
      seed_corpus = seed_host.work_root + '/corpus',
      existing = await remoteTreeShaQuiet(seed_host, seed_corpus)
    if (existing === corpus_sha) {
      console.log('[deploy] ' + seed_host.id + ' corpus cached')
      return
    }
    const label = 'deploy local->' + seed_host.id,
      cmd =
        shQuote(local_host.work_root + '/bin/msync') +
        ' push --insecure-dev-secret ' +
        shQuote(corpus_dir) +
        ' ' +
        shQuote(seed_host.ip + ':' + udp_port) +
        ' --ports ' +
        udp_ports +
        ' --cc ' +
        cc_default +
        ' --no-gitignore --progress --stall-timeout 60 --json',
      xfer_ms = Math.max(timeout_ms, 300000)
    console.log('[deploy] local->' + seed_host.id + ' via msync push')
    try {
      await serveStart(
        seed_host,
        seed_host.work_root,
        seed_corpus,
        udp_port,
        udp_ports,
        cc_default,
        CLEAN_WIPE
      )
      try {
        await hostMustStream(local_host, cmd, xfer_ms, label, 65000)
      } finally {
        await hostProcKill(
          local_host,
          '[m]sync push.*' + seed_host.ip + ':' + udp_port
        )
        await serveStop(seed_host, seed_host.work_root)
      }
    } catch (err) {
      console.warn(
        '[deploy] ' + seed_host.id + ' msync push fallback tar/ssh:',
        err
      )
      await tarFallbackDeploy(seed_host, bundle_path, timeout_ms)
    }
    const got = await treeSha256(seed_host, seed_corpus)
    shaAssert(label, corpus_sha, got)
    console.log('[deploy] ' + seed_host.id + ' ready')
  },
  corpusPullFromSeed = async (host, seed_host, conf, corpus) => {
    const { udp_port, udp_ports, cc_default, timeout_ms } = conf,
      { bundle_path, corpus_sha } = corpus,
      { id, work_root } = host,
      dst_corpus = work_root + '/corpus',
      seed_corpus = seed_host.work_root + '/corpus',
      existing = await remoteTreeShaQuiet(host, dst_corpus)
    if (existing === corpus_sha) {
      console.log('[deploy] ' + id + ' corpus cached')
      return
    }
    const label = 'deploy ' + seed_host.id + '->' + id,
      cmd =
        shQuote(work_root + '/bin/msync') +
        ' pull --insecure-dev-secret ' +
        shQuote(seed_host.ip + ':' + udp_port) +
        ' ' +
        shQuote(dst_corpus) +
        ' --ports ' +
        udp_ports +
        ' --cc ' +
        cc_default +
        ' --no-gitignore --progress --stall-timeout 60 --json',
      xfer_ms = Math.max(timeout_ms, 300000)
    console.log('[deploy] ' + seed_host.id + '->' + id + ' via msync pull')
    try {
      await hostMust(
        host,
        'rm -rf ' + shQuote(dst_corpus) + ' && mkdir -p ' + shQuote(dst_corpus),
        30000
      )
      await serveStart(
        seed_host,
        seed_host.work_root,
        seed_corpus,
        udp_port,
        udp_ports,
        cc_default,
        CLEAN_KEEP
      )
      try {
        await hostMustStream(host, cmd, xfer_ms, label, 65000)
      } finally {
        await hostProcKill(
          host,
          '[m]sync pull.*' + seed_host.ip + ':' + udp_port
        )
        await serveStop(seed_host, seed_host.work_root)
      }
    } catch (err) {
      console.warn('[deploy] ' + id + ' msync pull fallback tar/ssh:', err)
      await tarFallbackDeploy(host, bundle_path, timeout_ms)
    }
    const got = await treeSha256(host, dst_corpus)
    shaAssert(label, corpus_sha, got)
    console.log('[deploy] ' + id + ' ready')
  },
  deployAll = async (conf, do_build, host_li = conf.host_li) => {
    if (!host_li.length) {
      throw [ERR_CONF, 'no hosts in server.nt']
    }
    const { host_map } = conf,
      local_host = host_map.local,
      seed_host = host_map.sea || host_li.find((h) => h.inbound_udp && h.ssh),
      remote_li = host_li.filter((h) => h.ssh),
      boot_set = new Set(host_li.map((h) => h.id))
    if (seed_host && remote_li.length && !boot_set.has(seed_host.id)) {
      host_li = [...host_li, seed_host]
    }
    if (do_build) {
      await binBuild(conf, host_li)
    }
    const corpus = await corpusEnsure(conf)
    let next_idx = 0
    const worker = async () => {
      while (next_idx < host_li.length) {
        const idx = next_idx
        ++next_idx
        await bootstrapBin(host_li[idx], conf)
      }
    }
    await Promise.all(
      Array.from({ length: Math.min(DEPLOY_PAR, host_li.length) }, () =>
        worker()
      )
    )
    if (seed_host && remote_li.length) {
      await corpusSeedPush(local_host, seed_host, conf, corpus)
      for (const host of remote_li) {
        if (host.id !== seed_host.id) {
          await corpusPullFromSeed(host, seed_host, conf, corpus)
        }
      }
    } else {
      for (const host of remote_li) {
        await tarFallbackDeploy(host, corpus.bundle_path, conf.timeout_ms)
      }
    }
    return corpus
  }

if (import.meta.main) {
  const do_build = Bun.argv.includes('--build'),
    conf = await confLoad()
  await deployAll(conf, do_build)
}

export default deployAll
