#!/usr/bin/env -S bun
import { resolve } from 'path'
import confLoad from './confLoad.js'
import corpusEnsure from './corpusBuild.js'
import cleanAll from './clean.js'
import { schedRun } from './pairSched.js'
import { pairRun, pullCheck, smoothCheck } from './pairBench.js'
import { chartBuild } from './chartSvg.js'
import { textReadQuiet } from '@i18n.site/rs.action/util/benchMd.js'
import mdGen from './mdGen.js'

const ERR_RENDER = 8,
  argVal = (argv, flag) => {
    const idx = argv.indexOf(flag)
    return idx >= 0 && idx + 1 < argv.length ? argv[idx + 1] : ''
  },
  cliOptsParse = (argv = Bun.argv.slice(2)) => {
    const host_arg = argVal(argv, '--host'),
      timeout_arg = Number(argVal(argv, '--timeout')),
      host_filter_li = argv.includes('--local')
        ? ['local']
        : host_arg && !argv.includes('--all')
          ? host_arg
              .split(',')
              .map((s) => s.trim())
              .filter(Boolean)
          : []
    return {
      do_build: argv.includes('--build'),
      do_render: argv.includes('--render'),
      offline: argv.includes('--offline'),
      host_filter_li,
      timeout_ms: Number.isFinite(timeout_arg) && timeout_arg > 0 ? timeout_arg * 1000 : 0
    }
  },
  confSelect = (base_conf, opts) => {
    const { host_filter_li, timeout_ms } = opts,
      conf = timeout_ms > 0 ? { ...base_conf, timeout_ms } : base_conf
    if (!host_filter_li.length) {
      return conf
    }
    const filter_set = new Set(host_filter_li),
      pair_li = conf.pair_li.filter(({ src, dst }) =>
        host_filter_li.length === 1
          ? filter_set.has(src) || filter_set.has(dst)
          : filter_set.has(src) && filter_set.has(dst)
      ),
      used_set = new Set(pair_li.flatMap(({ src, dst }) => [src, dst])),
      host_li = conf.host_li.filter(({ id }) => used_set.has(id) || filter_set.has(id))
    return { ...conf, pair_li, host_li }
  },
  renderOnly = async (conf, offline) => {
    const raw = await textReadQuiet(resolve(conf.bench_dir, 'result.json'))
    if (!raw) {
      throw [ERR_RENDER, 'missing result.json in ' + conf.bench_dir]
    }
    const result = JSON.parse(raw),
      [img_url, by_scenario] = await chartBuild(
        conf,
        result.pair_res_li,
        result.s3_file_cnt,
        offline
      )
    await mdGen(conf, result, img_url, by_scenario)
    return result
  },
  benchAll = async (conf, corpus, offline = false) => {
    const { pair_li, host_map } = conf,
      { digest_map } = corpus
    console.log('[bench] pairs=' + pair_li.length + ' (orthogonal matching scheduler)')
    const pair_res_li = await schedRun(
        pair_li,
        (pair) => pairRun(pair, conf, digest_map),
        ({ src, dst }, active_cnt) =>
          console.log('[start] ' + src + '->' + dst + ' (active=' + active_cnt + ')'),
        ({ src, dst }, { scenarios: { s1_xz, s3_small } }) =>
          console.log(
            '[done] ' +
              src +
              '->' +
              dst +
              ' s1=' +
              s1_xz.msync.wall_s +
              's s3=' +
              s3_small.msync.wall_s +
              's'
          )
      ),
      smooth_pair_li = pair_li.slice(0, 2),
      smooth_li = []
    for (const { src, dst } of smooth_pair_li) {
      smooth_li.push(await smoothCheck(host_map[src], host_map[dst], conf, digest_map.s1_xz))
    }
    const first_pair = pair_li[0],
      s3_file_cnt = Number(String(digest_map.s3_small).split(' ')[0]) || 0,
      pull_res = first_pair
        ? await pullCheck(
            host_map[first_pair.src],
            host_map[first_pair.dst],
            conf,
            digest_map.s1_xz
          )
        : null,
      result = {
        generated_at: new Date().toISOString(),
        s3_file_cnt,
        blocked_li: conf.blocked_li,
        pair_res_li,
        smooth_li,
        pull_res
      },
      [img_url, by_scenario] = await chartBuild(conf, pair_res_li, s3_file_cnt, offline)
    await mdGen(conf, result, img_url, by_scenario)
    return result
  }

if (import.meta.main) {
  const opts = cliOptsParse(),
    conf = confSelect(await confLoad(), opts)
  if (opts.do_render) {
    await renderOnly(conf, opts.offline)
  } else {
    try {
      await cleanAll(conf)
      const corpus = await corpusEnsure(conf)
      await benchAll(conf, corpus, opts.offline)
    } finally {
      await cleanAll(conf)
    }
  }
}

export { benchAll, cliOptsParse, confSelect, renderOnly }
export default benchAll
