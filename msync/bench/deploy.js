#!/usr/bin/env -S bun
import confLoad from './confLoad.js'
import corpusEnsure from './corpusBuild.js'
import { hostMust, scpSend, shQuote } from './hostExec.js'

const ERR_CONF = 3,
  binBuild = async (conf) => {
    const { host_li, host_map, repo_root } = conf,
      local_host = host_map.local,
      target_set = new Set(host_li.map((h) => h.target))
    for (const target of target_set) {
      const cmd = target
        ? 'env -u RUSTC_WRAPPER cargo +nightly zigbuild --release --target ' +
          target +
          ' -p msync --bin msync'
        : 'env -u RUSTC_WRAPPER cargo +nightly build --release -p msync --bin msync'
      console.log('[build] ' + (target || 'host'))
      await hostMust(local_host, 'cd ' + shQuote(repo_root) + ' && ' + cmd, 300000)
    }
  },
  deployHost = async (host, conf, bundle_path) => {
    const { timeout_ms } = conf,
      { id, ssh, bin_path, work_root } = host,
      bin_dst = work_root + '/bin/msync'
    await hostMust(host, 'mkdir -p ' + shQuote(work_root + '/bin'), 30000)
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
  deployAll = async (conf, do_build) => {
    if (do_build) {
      await binBuild(conf)
    }
    const corpus = await corpusEnsure(conf),
      { bundle_path } = corpus,
      { host_li } = conf
    if (!host_li.length) {
      throw [ERR_CONF, 'no hosts in server.nt']
    }
    await Promise.all(host_li.map((host) => deployHost(host, conf, bundle_path)))
    return corpus
  }

if (import.meta.main) {
  const do_build = Bun.argv.includes('--build'),
    conf = await confLoad()
  await deployAll(conf, do_build)
}

export default deployAll
