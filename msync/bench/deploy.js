#!/usr/bin/env -S bun
import { mkdirSync } from 'fs'
import { dirname, resolve } from 'path'
import confLoad from './confLoad.js'
import corpusEnsure from './corpusBuild.js'
import { SSH_OPT_LI, hostMust, scpSend, shQuote, spawnProc } from './hostExec.js'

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
    const { id, ssh, bin_path } = host,
      qio_root = resolve(repo_root, '../../io/qio'),
      src_base = '/tmp/msync-bench-src',
      remote_mpath = src_base + '/net/mpath',
      remote_qio = src_base + '/io/qio',
      ssh_opts = SSH_OPT_LI.map(shQuote).join(' ')
    console.log('[build-remote] ' + id)
    await gitTarSend(qio_root, host, remote_qio, timeout_ms)
    await gitTarSend(repo_root, host, remote_mpath, timeout_ms)
    await hostMust(
      host,
      'ulimit -n 4096 2>/dev/null || true; cd ' +
        shQuote(remote_mpath) +
        ' && CARGO_BUILD_RUSTC_WRAPPER="" env -u RUSTC_WRAPPER cargo +nightly build --release -p msync --bin msync -j 4',
      600000
    )
    mkdirSync(dirname(bin_path), { recursive: true })
    const pull_cmd =
        'ssh ' +
        ssh_opts +
        ' ' +
        shQuote(ssh) +
        ' ' +
        shQuote('gzip -1 -c ' + remote_mpath + '/target/release/msync') +
        ' | gzip -d -c > ' +
        shQuote(bin_path) +
        ' && chmod +x ' +
        shQuote(bin_path),
      [code, stdout, stderr] = await spawnProc(['bash', '-c', pull_cmd], timeout_ms)
    if (code !== 0) {
      throw [ERR_SYNC, id, 'pull-bin', code, stderr || stdout]
    }
  },
  binBuild = async (conf, host_li) => {
    const { host_map, repo_root, timeout_ms } = conf,
      local_host = host_map.local,
      local_target_set = new Set(
        host_li.filter((h) => h.build_mode !== BUILD_MODE_REMOTE).map((h) => h.target)
      )
    for (const target of local_target_set) {
      const cmd = target
        ? 'TMPDIR=/var/tmp env -u RUSTC_WRAPPER cargo +nightly zigbuild --release --target ' +
          target +
          ' -p msync --bin msync'
        : 'TMPDIR=/var/tmp env -u RUSTC_WRAPPER cargo +nightly build --release -p msync --bin msync'
      console.log('[build] ' + (target || 'host'))
      await hostMust(local_host, 'cd ' + shQuote(repo_root) + ' && ' + cmd, 300000)
    }
    const remote_build_li = host_li.filter((h) => h.build_mode === BUILD_MODE_REMOTE && h.ssh)
    for (const host of remote_build_li) {
      await remoteBinBuild(host, repo_root, timeout_ms)
    }
  },
  deployHost = async (host, conf, bundle_path) => {
    const { timeout_ms } = conf,
      { id, ssh, bin_path, work_root } = host,
      bin_dst = work_root + '/bin/msync'
    await hostMust(host, 'mkdir -p ' + shQuote(work_root + '/bin'), 60000)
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
    if (ssh) {
      const remote_bundle = work_root + '/corpus.tar.gz',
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
    }
    const ver = await hostMust(host, shQuote(bin_dst) + ' --version', 60000)
    console.log('[deploy] ' + id + ' ready (' + ver + ')')
  },
  deployAll = async (conf, do_build, host_li = conf.host_li) => {
    if (!host_li.length) {
      throw [ERR_CONF, 'no hosts in server.nt']
    }
    if (do_build) {
      await binBuild(conf, host_li)
    }
    const corpus = await corpusEnsure(conf),
      { bundle_path } = corpus
    let next_idx = 0
    const worker = async () => {
      while (next_idx < host_li.length) {
        const idx = next_idx
        ++next_idx
        await deployHost(host_li[idx], conf, bundle_path)
      }
    }
    await Promise.all(Array.from({ length: Math.min(DEPLOY_PAR, host_li.length) }, () => worker()))
    return corpus
  }

if (import.meta.main) {
  const do_build = Bun.argv.includes('--build'),
    conf = await confLoad()
  await deployAll(conf, do_build)
}

export default deployAll
