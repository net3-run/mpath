#!/usr/bin/env -S bun
import confLoad from './confLoad.js'
import corpusEnsure from './corpusBuild.js'
import cleanAll from './clean.js'
import { schedRun } from './pairSched.js'
import { pairRun, pullCheck, smoothCheck } from './pairBench.js'
import { chartBuild } from './chartSvg.js'
import readmeUpdate from './readmeSync.js'

const benchAll = async (conf, corpus) => {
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
      ? await pullCheck(host_map[first_pair.src], host_map[first_pair.dst], conf, digest_map.s1_xz)
      : null,
    result = {
      generated_at: new Date().toISOString(),
      s3_file_cnt,
      blocked_li: conf.blocked_li,
      pair_res_li,
      smooth_li,
      pull_res
    },
    [img_url, by_scenario] = await chartBuild(conf, pair_res_li, s3_file_cnt)
  await readmeUpdate(conf, result, img_url, by_scenario)
  return result
}

if (import.meta.main) {
  const conf = await confLoad()
  try {
    await cleanAll(conf)
    const corpus = await corpusEnsure(conf)
    await benchAll(conf, corpus)
  } finally {
    await cleanAll(conf)
  }
}

export default benchAll
