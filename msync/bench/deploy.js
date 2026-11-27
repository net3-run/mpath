#!/usr/bin/env -S bun
import { resolve } from 'path'
import confLoad from './confLoad.js'
import corpusEnsure from './corpusBuild.js'
import { hostMust, scpSend, shQuote, spawnProc } from './hostExec.js'

const ERR_CONF = 3,
  ERR_SYNC = 7,
  BUILD_MODE_REMOTE = 'remote',
  RSYNC_SRC_EXCL = ['--exclude=target', '--exclude=.git', '--exclude=node_modules'],
  rsyncDir = async (src_dir, ssh, dst_dir, timeout_ms) => {
    const argv = [
        'rsync',
        '-az',
        '--delete',
        ...RSYNC_SRC_EXCL,
        src_dir + '/',
        ssh + ':' + dst_dir + '/'
      ],
      [code, stdout, stderr] = await spawnProc(argv, timeout_ms)
    if (code !== 0) {
      throw [ERR_SYNC, ssh, 'rsync ' + src_dir, code, stderr || stdout]
    }
  },
  remoteBinBuild = async (host, repo_root, timeout_ms) => {
    const { id, ssh, work_root } = host,
      qio_root = resolve(repo_root, '../../io/qio'),
      src_base = '/tmp/msync-bench-src',
      remote_mpath = src_base + '/net/mpath',
      remote_qio = src_base + '/io/qio',
      bin_dst = work_root + '/bin/msync'
    console.log('[build-remote] ' + id)
    await hostMust(
      host,
      'mkdir -p ' +
        shQuote(remote_mpath) +
        ' ' +
        shQuote(remote_qio) +
        ' ' +
        shQuote(work_root + '/bin'),
      30000
    )
    await rsyncDir(qio_root, ssh, remote_qio, timeout_ms)
    await rsyncDir(repo_root, ssh, remote_mpath, timeout_ms)
    await hostMust(
      host,
      'cd ' +
        shQuote(remote_mpath) +
        ' && env -u RUSTC_WRAPPER cargo +nightly build --release -p msync --bin msync' +
        ' && cp target/release/msync ' +
        shQuote(bin_dst) +
        ' && chmod +x ' +
        shQuote(bin_dst),
      600000
    )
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
      { id, ssh, bin_path, work_root, build_mode } = host,
      bin_dst = work_root + '/bin/msync'
    await hostMust(host, 'mkdir -p ' + shQuote(work_root + '/bin'), 30000)
    if (build_mode !== BUILD_MODE_REMOTE) {
      await scpSend(bin_path, host, bin_dst + '.new', timeout_ms)
      await hostMust(
        host,
        'mv ' +
          shQuote(bin_dst + '.new') +
          ' ' +
          shQuote(bin_dst) +
          ' && chmod +x ' +
          shQuote(bin_dst),
        30000
      )
    }
    if (ssh) {
      const remote_bundle = work_root + '/corpus.tar.gz'
      await scpSend(bundle_path, host, remote_bundle, timeout_ms)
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
        timeout_ms
      )
    }
    const ver = await hostMust(host, shQuote(bin_dst) + ' --version', 15000)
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
    await Promise.all(host_li.map((host) => deployHost(host, conf, bundle_path)))
    return corpus
  }

if (import.meta.main) {
  const do_build = Bun.argv.includes('--build'),
    conf = await confLoad()
  await deployAll(conf, do_build)
}

export default deployAll
